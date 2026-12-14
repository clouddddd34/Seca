# Seca v0.1.0-rc.2

Experimental Windows x86_64 candidate for reviewing authorization coverage on changed application routes. The archive contains `seca.exe`, the [CI guide](AUTHORIZATION-COVERAGE.md), sample inputs, source provenance, and dependency notices. The extracted binary runs without Rust or Python installed. The binary is unsigned.

## Changes

- `matrix-check` validates reviewed and draft rules, and lists unresolved rules and missing test links.
- `coverage-check` compares base and proposed route manifests with a reviewed matrix and test results for the proposed commit. Coverage gaps appear in the report while valid inputs still exit successfully.
- Authenticated replay requires dedicated `SECA_` token variables and `SECA_REPLAY_ORIGIN` configured independently of the replay file. Set the approved scheme, host, and port in the launch environment before running an authenticated replay.

## Pilot evidence

In a retrospective pilot on two commits from a team-owned FastAPI app, Seca matched a prior manual inventory of seven additions or direct handler changes in one router. The corresponding matrix entries were drafts, and Seca reported all seven as awaiting approval. Two existing local audit tests passed on the newer revision. The same reviewer did both passes, and no pull request reviews or independent agent comparison were available. The pilot does not measure review time saved or improved vulnerability detection.

A live CI pilot still needs a repeatable app-specific route exporter, a maintainer-reviewed matrix, and test results collected by the app's CI. The included sample inputs let you run both a report with a coverage gap and a report with that gap resolved.
