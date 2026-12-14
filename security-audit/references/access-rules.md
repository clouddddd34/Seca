# Access rules

Build a compact matrix for the relevant workflows. Request test accounts through the environment's normal credential mechanism; do not ask users to paste passwords into the matrix.

| Actor / role | Resource relationship | Action | Expected result | Rule source | Confidence |
| --- | --- | --- | --- | --- | --- |
| Member A | Own invoice | Read | Allow | Product requirement | Confirmed |
| Member A | Member B's invoice, same organization | Read | Unknown | Not documented | Needs clarification |
| Member A | Different organization's invoice | Read | Deny | Tenant isolation tests | Inferred |
| Anonymous | Private invoice | Read | Deny | Product requirement | Confirmed |

## Store the matrix in the repository

Run `seca matrix-check MATRIX.json` to validate a version 1 JSON matrix. See `examples/authorization-matrix.json` in the Seca source checkout for three rows drawn from the local FastAPI fixture. Use the route's uppercase HTTP method and exact framework path template, such as `/invoices/{invoice_id}`. Give each row a unique `id` and fill in `role`, `relationship`, and `action` with lowercase identifiers using letters, digits, underscores, or hyphens.

Use `review: "draft"` until a maintainer approves the rule. `decision` accepts `"allow"`, `"deny"`, or `"undecided"`. An approved rule must have an allow or deny decision and a `rule_source` pointing to the reviewed requirement. Add a `test_ref` that identifies an existing repository test case when one is available. Store references without credentials, live record identifiers, or personal data.

The command prints JSON. `unresolved_rule_ids` lists draft rules, including drafts with a proposed decision. `missing_test_link_ids` lists rows without a test reference. A valid matrix exits successfully even when either list has entries. Invalid matrices exit nonzero. The command performs a local structure check and does not run application tests, resolve references, discover routes, or verify reviewer identity.

Check both horizontal boundaries (two users with the same role) and vertical boundaries (different privileges). Consider tenant membership, ownership transfers, expired invitations, and revoked roles when relevant.

For a request replay, establish a successful authorized baseline. Change only the identity or resource relationship under test, using test-owned resources. Ensure cookies, authorization headers, CSRF tokens, and client session state correspond to the intended account; mixed sessions invalidate the result. Do not follow a redirect outside scope. Avoid automatic retries of state-changing requests.

Compare actual data access or state transitions, not only HTTP status codes. A 200 response can contain an access-denied page; a denied response can still accompany an unintended state change. Observe only the minimum data required to establish the outcome.
