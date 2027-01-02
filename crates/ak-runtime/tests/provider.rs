use ak_core::{AttemptId, EventId, RunId, WorkflowId, provider::*};
use ak_runtime::provider::*;
use std::sync::atomic::AtomicBool;

fn message(content: Content) -> Message {
    Message {
        id: MessageId {
            event: EventId::new(),
            index: 0,
        },
        content,
    }
}
fn request() -> Request {
    Request {
        provider: "scripted".into(),
        model: "fixture".into(),
        revision: 1,
        max_output_tokens: 16,
        streaming: true,
        tools: vec![ToolSpec {
            name: "fixture.lookup".into(),
            version: 1,
        }],
        messages: vec![
            message(Content::System("pinned".into())),
            message(Content::User("goal".into())),
        ],
    }
}
fn proposal(arguments: &str) -> ToolProposal {
    ToolProposal {
        call_id: "call".into(),
        name: "fixture.lookup".into(),
        version: 1,
        arguments: arguments.into(),
    }
}
fn end() -> Update {
    Update::Terminal(Terminal {
        reason: FinishReason::Stop,
        usage: Usage::default(),
    })
}
fn text(t: &str) -> Update {
    Update::Delta(Delta::Text(t.into()))
}

#[test]
fn context_keeps_instruction_and_active_group() {
    let mut r = request();
    let caps = ScriptedProvider.capabilities();
    let pinned = r.messages[0].clone();
    r.messages.push(message(Content::Assistant {
        text: String::new(),
        proposal: Some(proposal("{}")),
    }));
    r.messages.push(message(Content::Tool {
        call_id: "call".into(),
        result: "42".into(),
    }));
    r.messages.push(message(Content::Assistant {
        text: "done".into(),
        proposal: None,
    }));
    let goal = message(Content::User("new".into()));
    r.messages.push(goal.clone());
    let counter = |r: &Request| Some(r.messages.len() as u64 * 30_000);
    assert_eq!(
        r.clone().select(&caps, ContextPolicy::Reject, 1, counter),
        Err(Invalid::Context)
    );
    let selected = r
        .clone()
        .select(
            &caps,
            ContextPolicy::TruncateOldestCompleteGroup,
            1,
            counter,
        )
        .unwrap();
    assert_eq!(selected.request.messages, vec![pinned, goal]);
    assert_eq!(selected.omitted_groups, 1);
    r.messages.remove(3);
    assert_eq!(
        r.select(
            &caps,
            ContextPolicy::TruncateOldestCompleteGroup,
            1,
            counter
        ),
        Err(Invalid::History)
    );
}
#[test]
fn reject_bad_references_and_profiles() {
    let mut r = request();
    let caps = ScriptedProvider.capabilities();
    assert!(
        r.clone()
            .select(&caps, ContextPolicy::Reject, 1, |_| Some(u64::MAX))
            .is_err()
    );
    r.revision = 2;
    assert_eq!(
        r.clone()
            .select(&caps, ContextPolicy::Reject, 1, fixture_bound),
        Err(Invalid::Capability)
    );
    let w = WorkflowId::new();
    let run = RunId::new();
    let reference = MessageRef {
        workflow: w,
        run,
        id: r.messages[0].id,
    };
    let lookup = |_: MessageRef| Some(r.messages[0].clone());
    assert!(Request::resolve(w, &[run], &[reference], lookup).is_ok());
    assert!(Request::resolve(w, &[run], &[reference, reference], lookup).is_err());
    assert!(Request::resolve(WorkflowId::new(), &[run], &[reference], lookup).is_err());
    assert!(Request::resolve(w, &[run, run], &[reference], lookup).is_err());
}
#[test]
fn complete_fixture_call_requires_terminal_then_matching_result() {
    let mut r = request();
    let cancelled = AtomicBool::new(false);
    let run = |r: &Request| {
        let stream = ScriptedProvider
            .start(
                r,
                DispatchContext {
                    attempt: AttemptId::new(),
                    cancelled: &cancelled,
                },
            )
            .unwrap();
        consume(r, stream, &cancelled, &[], |_| Ok::<_, ()>(())).unwrap()
    };
    let state = run(&r);
    let t = state.proposal().unwrap().clone();
    assert_eq!(t.arguments, r#"{"key":"answer"}"#);
    r.messages.push(message(Content::Assistant {
        text: String::new(),
        proposal: Some(t.clone()),
    }));
    assert!(
        r.clone()
            .select(
                &ScriptedProvider.capabilities(),
                ContextPolicy::Reject,
                1,
                fixture_bound
            )
            .is_err()
    );
    r.messages.push(message(Content::Tool {
        call_id: t.call_id,
        result: "42".into(),
    }));
    assert_eq!(run(&r).text(), "Fixture result: 42");
}
#[test]
fn rejects_partial_calls_duplicate_keys_and_missing_or_duplicate_ends() {
    let c = AtomicBool::new(false);
    let run = |updates: Vec<Update>| {
        consume(&request(), updates.into_iter().map(Ok), &c, &[], |_| {
            Ok::<_, ()>(())
        })
    };
    for args in [
        "{",
        r#"{"key":"a","key":"b"}"#,
        r#"{"nested":{"x":1,"x":2}}"#,
        "[]",
        "{} {}",
    ] {
        assert!(proposal(args).validate().is_err());
    }
    assert!(run(vec![Update::Delta(Delta::Tool(proposal("{}")))]).is_err());
    assert!(run(vec![text("a"), end(), end()]).is_err());
    assert!(run(vec![text("a")]).is_err());
    let mut s = StreamState::default();
    s.push(&Frame {
        sequence: 1,
        delta: Delta::Tool(proposal("{}")),
    })
    .unwrap();
    assert!(s.proposal().is_none());
    assert!(
        s.finish(&Terminal {
            reason: FinishReason::Length,
            usage: Usage::default()
        })
        .is_err()
    );
    assert!(s.proposal().is_none());
}
#[test]
fn split_secrets_and_structured_arguments_are_safe() {
    let c = AtomicBool::new(false);
    let secrets = vec!["password".into(), "word!".into()];
    for i in 1..8 {
        let input = "password!";
        let stream = [
            text(&input[..i]),
            Update::Delta(Delta::Usage(Usage::default())),
            text(&input[i..]),
            end(),
        ];
        let state = consume(
            &request(),
            stream.into_iter().map(Ok),
            &c,
            &secrets,
            |frame| {
                assert!(!serde_json::to_string(frame).unwrap().contains("password"));
                Ok::<_, ()>(())
            },
        )
        .unwrap();
        assert_eq!(state.text(), "[REDACTED]");
    }
    let tool = proposal(r#"{"key":"pa\u0073sword"}"#);
    assert_eq!(
        consume(
            &request(),
            [Ok(Update::Delta(Delta::Tool(tool)))],
            &c,
            &secrets,
            |_| Ok::<_, ()>(())
        ),
        Err(StreamError::Invalid(Invalid::Sensitive))
    );
}
#[test]
fn frame_count_size_sequence_and_usage_monotonicity() {
    let mut s = StreamState::default();
    let frame = |sequence, input| Frame {
        sequence,
        delta: Delta::Usage(Usage {
            input,
            ..Default::default()
        }),
    };
    assert!(s.push(&frame(2, 0)).is_err());
    assert!(
        s.push(&Frame {
            sequence: 1,
            delta: Delta::Text("x".repeat(MAX_FRAME))
        })
        .is_err()
    );
    s.push(&frame(1, 5)).unwrap();
    assert_eq!(s.push(&frame(2, 4)), Err(Invalid::Usage));
    for i in 2..=MAX_FRAMES {
        s.push(&frame(i, 5)).unwrap()
    }
    assert_eq!(s.push(&frame(MAX_FRAMES + 1, 5)), Err(Invalid::Limit));
    assert_eq!(s.count(), MAX_FRAMES);
    let mut s = StreamState::default();
    for i in 1..=100 {
        let result = s.push(&Frame {
            sequence: i,
            delta: Delta::Text("x".repeat(3900)),
        });
        if i == 100 {
            panic!("unbounded stream")
        }
        if result == Err(Invalid::Limit) {
            break;
        }
    }
    assert!(s.bytes() <= MAX_STREAM);
}
#[test]
fn cancel_and_sink_failure_stop_pulls() {
    let cancelled = AtomicBool::new(true);
    let f = || std::iter::once_with(|| panic!("pulled after cancellation"));
    assert_eq!(
        consume(&request(), f(), &cancelled, &[], |_| Ok::<_, ()>(())),
        Err(StreamError::Cancelled)
    );
    let stream = std::iter::once(Ok(text(&"x".repeat(4096)))).chain(f());
    assert_eq!(
        consume(&request(), stream, &AtomicBool::new(false), &[], |_| Err(1)),
        Err(StreamError::Sink(1))
    );
}
