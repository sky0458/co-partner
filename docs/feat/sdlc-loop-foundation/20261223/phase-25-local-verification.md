# Phase 25 — trusted CI freshness and delivery provider proof foundation

- Candidate freshness comes directly from immutable candidates.created_at_ms and source execution work ref. The GitHub run's fresh creation instant and exact branch are necessary; historical same-SHA runs cannot be relabeled per item or epoch.
- Full bounded per-event scans twice; disagreeing authoritative head is emitted as persistent conflict observation, not accepted. Exact request filters and two-page/multi-event fixture tests; at 1000 total results fail closed.
- All GitHub verify/latest calls have 30s overall bound including queueing.
- Read-only GitHub delivery proof adapter checks numeric repo identity, exact refs, direct fast-forward or exact ordered two-parent merge with candidate tree, trusted compare ancestry and stable target reread. Release proof checks published release ID, exact lightweight tag and bounded uploaded asset SHA256 set. This foundation alone does not authorize or complete external delivery.
- Six provider native fixture tests, including same SHA new epoch, root policy pin, identity, pagination and merge tree mismatch; no actual external action or live provider access.
