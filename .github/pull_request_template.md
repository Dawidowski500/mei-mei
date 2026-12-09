## Summary

<!-- What does this PR do and why? 1-3 sentences. -->

## Type of code change

<!-- Tick everything that applies. -->

- [ ] New feature (new retailer, category, command or panel)
- [ ] Bug fix
- [ ] Retailer parser change (a site changed its markup, URL or product ID)
- [ ] Alert logic or thresholds (`alerts.json`, deal rules)
- [ ] Discord launcher / embeds / slash commands (`discord_gateway.py`)
- [ ] Saved state or config format (`state.rs`, price history, `alerts.json`)
- [ ] CI, tests or tooling
- [ ] Docs only
- [ ] Refactor with no behaviour change

## What changed

<!-- List the files or areas touched and what changed in each. -->

## Existing behaviour

- [ ] GPU, RAM and PS5 Pro tracking not touched by this PR still work as before
- [ ] Saved price history and `alerts.json` from the previous version still load

## Testing

- [ ] `cargo fmt --check`
- [ ] `cargo clippy --locked --all-targets -- -D warnings`
- [ ] `cargo test --locked`
- [ ] `python -m unittest discover -s tests` (needs `pip install -r requirements-gateway.txt`)
- [ ] Parser changes: checked against a real page from a normal network, not only a fixture

<!-- Paste anything notable: new tests added, a live `--check` run, or what you could not verify. -->

## Notes for reviewers

<!-- Defaults you chose, risks, follow-ups. Delete if empty. -->
