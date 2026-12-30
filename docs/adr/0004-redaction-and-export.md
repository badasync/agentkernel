# ADR 0004: Redaction and export boundary

Status: Accepted

## Context

Mock payloads can exercise secret handling without credentials. JSONL exports create another sensitive persistence surface.

## Decision

Register exact secret strings in the mock recording path, reject empty values, and recursively replace occurrences leftmost-longest with `[REDACTED]` in string values and JSON object keys before envelope construction and hashing. Abort on redacted-key collisions. Validate a complete run before export. Use one JSON envelope per line, clean stdout, and same-directory temporary files with no-overwrite persistence.

## Consequences

The demo proves its generated canary is absent from storage and exports. Unregistered or transformed secrets can remain. Exports can be sensitive and need operator-controlled destinations. Generic secret detection, encryption, retention controls, and streaming export are deferred.
