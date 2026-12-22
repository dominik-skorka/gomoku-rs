# Parity fixture generator

`export_fixtures.py` exports golden fixtures from the Python reference
implementation into `tests/fixtures/parity/`. Usage, the reference commit
and the fixture list are in [docs/PARITY.md](../../docs/PARITY.md); the
design is in [ADR 0002](../../docs/adr/0002-parity-fixtures.md).

```bash
LOGFIRE_IGNORE_NO_CONFIG=1 uv run --no-sync --project ../gomoku \
  python -I tools/parity/export_fixtures.py [--out DIR] [--update-reference] \
  [--only-api | --only-review]
```

A full run takes about 50 minutes (see `docs/PARITY.md`) and writes every
file except `review.json`. That one comes from an earlier Python commit
(`review_reference_commit` in `manifest.json`): check it out and run with
`--only-review`. `--only-api` writes only the REST API's
`api_*.json`. Both modes also write `manifest.json`.

Before
writing the engine fixtures, a full run checks that Python's JIT and pure-Python candidates and
evaluations agree on every brain position.
