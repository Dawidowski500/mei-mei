## Summary

<!-- What does this PR do and why? 1-3 sentences. -->

## Type of code change

<!-- Tick everything that applies. -->

- [ ] New feature (new retailer, category, command or panel)
- [ ] Bug fix
- [ ] Retailer parser change (a site changed its markup, URL or product ID)
- [ ] Alert logic or thresholds (`alerts.json`, deal rules)
- [ ] Discord bot / embeds / slash commands (`meimei/bot.py`, `meimei/dashboard.py`)
- [ ] Saved state or config format (`meimei/state.py`, price history, `alerts.json`)
- [ ] CI, tests or tooling
- [ ] Docs only
- [ ] Refactor with no behaviour change

## What changed

<!-- List the files or areas touched and what changed in each. -->

## Existing behaviour

- [ ] GPU and RAM tracking not touched by this PR still work as before
- [ ] Saved price history and `alerts.json` from the previous version still load

## Testing

- [ ] `uv run ruff format --check .`
- [ ] `uv run ruff check .`
- [ ] `uv run python -m unittest discover -s tests`
- [ ] Parser changes: checked against a real page from a normal network, not only a fixture

<!-- Paste anything notable: new tests added, a live `--check` run, or what you could not verify. -->

## Notes for reviewers

<!-- Defaults you chose, risks, follow-ups. Delete if empty. -->
