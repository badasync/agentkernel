# Security policy

## Scope and supported versions

Agent Kernel is unreleased; no version currently receives security updates. The current milestone is a local mock recorder and replay tool, not a sandbox, production agent runtime, or security-certified system. See [docs/threat-model.md](docs/threat-model.md) for implemented controls and limitations.

## Reporting a vulnerability

The repository is hosted at `https://github.com/badasync/agentkernel`. Do **not** submit vulnerability details to a public issue or publish unredacted event logs. Use GitHub's **Security → Report a vulnerability** private advisory flow at `https://github.com/badasync/agentkernel/security/advisories/new` once Private Vulnerability Reporting is confirmed enabled in repository settings. Until confirmed active, avoid posting sensitive vulnerability details publicly.

Include the affected commit, operating system, command or code path, impact, and a minimal reproduction. Remove credentials, proprietary prompts, personal data, and unregistered sensitive values from traces. Exact-value redaction does not guarantee that a trace is safe to share.

Coordinated disclosure is preferred. No response-time service-level commitment is made by this initial policy.

## Security invariants for future runtime work

External execution is default-deny. Persist intent before side effects, bind approvals to immutable action details, and never automatically retry an ambiguous external outcome. Arbitrary external tools do not have exactly-once execution semantics. Physical industrial actuation requires a separate independently reviewed safety design.
