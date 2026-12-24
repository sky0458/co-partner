# Phase 24 — GitHub read-only CI authority

- Fixed official HTTPS origin; GET only, no redirect/proxy, 5s connect/10s request and 2MiB response bounds, 30s latest deadline.
- Explicit operator-bound repository numeric ID, workflow numeric ID, path and reviewed immutable workflow blob; candidate SHA and same repository head. Whole workflow check, no untrusted artifact digest. Push/workflow_dispatch only; provider numbers, attempt and terminal phase order determine current authority. Complete bounded event-specific enumeration required.
- Three native provider contract fixture tests (including modified trusted workflow and recreated repository). No live GitHub validation: unauthenticated official API connection timed out; no account token reused and no provider write.
- HTTP request authorization now expires even across slow request body; actual loopback origin/role/expiry and resource bounds test passed. Trusted reverse proxy duties explicit.
- No remote commit/merge/release or actual external execution.
