# Parity fixture generator

`export_fixtures.py` exports golden fixtures from the Python reference
implementation into `tests/fixtures/parity/`. Usage, the reference commit
and the fixture list are in [docs/PARITY.md](../../docs/PARITY.md); the
design is in [ADR 0002](../../docs/adr/0002-parity-fixtures.md).

```bash
LOGFIRE_IGNORE_NO_CONFIG=1 uv run --no-sync --project ../gomoku \
  python -I tools/parity/export_fixtures.py [--out DIR] [--update-reference]
```

A full run takes about 5 minutes, mostly the depth-3 brain searches. Before
writing, the script checks that Python's JIT and pure-Python candidates and
evaluations agree on every brain position.
