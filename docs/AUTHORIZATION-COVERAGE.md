# Authorization coverage in CI

Run this after the application's existing tests publish their results:

```sh
seca coverage-check base-routes.json proposed-routes.json matrix.json test-results.json
```

The report lists added and modified routes and identifies gaps on each one. A well-formed report exits successfully even when it contains gaps. Invalid inputs exit nonzero.

## CI inputs

| Input | Version 1 fields |
| --- | --- |
| Base and proposed manifests | `schema_version: 1`, `revision` with the full lowercase Git commit hash, and `routes` with `method`, `path`, and `fingerprint` |
| Authorization matrix | The proposed revision's [reviewed matrix](../examples/authorization-matrix.json), using `schema_version: 1` and `rules` with route, role, relationship, action, decision, review state, source, and test link |
| Test results | `schema_version: 1`, `revision` equal to the proposed manifest's revision, and `tests` with `test_ref` and `status` per result |

Export both route inventories from the same route source with the same fingerprint algorithm. Use uppercase methods and exact framework templates. Each fingerprint is lowercase SHA-256 hex for a deterministic description of the route. Include the handler and applicable authorization configuration in that description so those changes can affect the fingerprint. Keep the commit hash as the manifest revision. A fingerprint change marks a route as modified. Removed routes and unchanged fingerprints are outside the report's coverage.

Publish test results from the test job for the proposed commit, using the same test identifiers as the matrix. Each result may be `passed`, `failed`, or `skipped`. A missing result or test link remains a gap. Keep collection and test reporting in your existing CI jobs. Seca reads the resulting files locally. The revision check compares the supplied metadata. The CI job is responsible for producing trustworthy inputs and collecting the relevant authorization tests.

The check treats an approved rule with a passing linked test as covered for that row. Draft rows and routes without an approved rule remain visible. Review the application policy to decide which roles and relationships need rows.

## Sample pull request

The [example inputs](../examples/coverage/) model a synthetic pull request that adds `GET /status`. From the extracted Windows archive, run these commands in PowerShell:

```powershell
.\seca.exe --version
.\seca.exe coverage-check examples/coverage/base.json examples/coverage/proposed.json examples/authorization-matrix.json examples/coverage/test-results.json
.\seca.exe coverage-check examples/coverage/base.json examples/coverage/proposed.json examples/coverage/reviewed-matrix.json examples/coverage/test-results.json
```

From a source checkout, run both examples with Cargo:

```sh
cargo run --locked -- coverage-check examples/coverage/base.json examples/coverage/proposed.json examples/authorization-matrix.json examples/coverage/test-results.json
cargo run --locked -- coverage-check examples/coverage/base.json examples/coverage/proposed.json examples/coverage/reviewed-matrix.json examples/coverage/test-results.json
```

The first report shows `missing_approved_rule`. The second uses the reviewed rule and its sample passing result, so it lists the route with an empty `gaps` array. The repository's pull request workflow runs these examples and the Rust tests.
