# Access rules

Build a compact matrix for the relevant workflows. Request test accounts through the environment's normal credential mechanism; do not ask users to paste passwords into the matrix.

| Actor / role | Resource relationship | Action | Expected result | Rule source | Confidence |
| --- | --- | --- | --- | --- | --- |
| Member A | Own invoice | Read | Allow | Product requirement | Confirmed |
| Member A | Member B's invoice, same organization | Read | Unknown | Not documented | Needs clarification |
| Member A | Different organization's invoice | Read | Deny | Tenant isolation tests | Inferred |
| Anonymous | Private invoice | Read | Deny | Product requirement | Confirmed |

## Verify from the visitor's role

Collect verification evidence yourself through the available authorized channels. Look for the app's reviewed rules, existing test results, and CI artifacts. If a result is missing and an approved synthetic environment is available, inspect the existing test command and run the relevant regression check. Use an existing authorized connector or read-only connection for permission metadata. Ask the owner only for the access or intended rule that still blocks a conclusion. When only a public URL is available, record the public checks you can complete and name the evidence missing for each unresolved claim.

Use the actor and access path named in the rule when judging the evidence. For anonymous access, look for the application team's existing regression results from a clean signed-out context with no inherited login or privileged credentials. For member access, use results attributed to the corresponding ordinary test role. A dashboard session or elevated database connection can show configuration and establish that a synthetic fixture exists. It cannot establish what a visitor can read through the application.

Use application-owned tests against synthetic fixtures. For example, a test report can show that a signed-out visitor received the expected public sample and that a private sample was withheld. The public sample confirms the relevant read path works. Record the roles, expected outcomes, revision, environment, and test reference. When the project supplies a route manifest, reviewed matrix, and test results, use the existing Rust `seca coverage-check` command to report missing or incomplete links. A coverage report reflects the supplied test evidence.

For Supabase, inspect the configured Data API schemas, effective `anon` grants, and applicable [row-level security policies](https://supabase.com/docs/guides/database/postgres/row-level-security). Consider whether policies apply through the interface the app exposes, including relevant views or functions. A [publishable or legacy `anon` key](https://supabase.com/docs/guides/getting-started/api-keys) in the frontend identifies the client access path. Record specific policy conclusions separately from observations of frontend assets. If applicable policy evidence or visitor-role results are unavailable, state which access claim remains unverified.

## Store the matrix in the repository

Run `seca matrix-check MATRIX.json` to validate a version 1 JSON matrix. See `examples/authorization-matrix.json` in the Seca source checkout for three rows drawn from the local FastAPI fixture. Use the route's uppercase HTTP method and exact framework path template, such as `/invoices/{invoice_id}`. Give each row a unique `id` and fill in `role`, `relationship`, and `action` with lowercase identifiers using letters, digits, underscores, or hyphens.

Use `review: "draft"` until a maintainer approves the rule. `decision` accepts `"allow"`, `"deny"`, or `"undecided"`. An approved rule must have an allow or deny decision and a `rule_source` pointing to the reviewed requirement. Add a `test_ref` that identifies an existing repository test case when one is available. Store references without credentials, live record identifiers, or personal data.

The command prints JSON. `unresolved_rule_ids` lists draft rules, including drafts with a proposed decision. `missing_test_link_ids` lists rows without a test reference. A valid matrix exits successfully even when either list has entries. Invalid matrices exit nonzero. The command performs a local structure check and does not run application tests, resolve references, discover routes, or verify reviewer identity.

Check both horizontal boundaries (two users with the same role) and vertical boundaries (different privileges). Consider tenant membership, ownership transfers, expired invitations, and revoked roles when relevant.

For a request replay, establish a successful authorized baseline. Change only the identity or resource relationship under test, using test-owned resources. Ensure cookies, authorization headers, CSRF tokens, and client session state correspond to the intended account; mixed sessions invalidate the result. Do not follow a redirect outside scope. Avoid automatic retries of state-changing requests.

Compare actual data access or state transitions, not only HTTP status codes. A 200 response can contain an access-denied page; a denied response can still accompany an unintended state change. Observe only the minimum data required to establish the outcome.
