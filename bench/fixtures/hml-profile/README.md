# Recorded HML profile

The profile both bench engines (Electron and KarUI) run HML's main process against, so neither fetches the catalog during a run.

- `settings.json`: synthetic. HML's defaults with `favoriteGames: ["lethal-company","repo","valheim"]`, `lastGame: "repo"`, `gameColors: true`, `updateNotifications: false`.
- `cache/ecosystem.json`: the catalog HML fetched from Thunderstore's public schema API (369 games), kept as recorded. Only `fetchedAt` is rewritten per run.
- Recorded: 2026-12-20, from HML commit `634a969c2c3463917f59b4aefc592306becb981e` (staged at `target/stage/electron`).

`bench/prepare-profile.mjs` copies this directory to `<appDataDir>/hml/`, creates an empty `<appDataDir>/steam-empty/`, points `steamRootOverride` at it and sets `fetchedAt` to now, so the cache is always fresh (HML refetches after 24 h).

## Re-recording

```
node scripts/stage-hml.mjs --hml ~/Documents/GitHub/hml
node bench/record/record-profile.mjs --hml ~/Documents/GitHub/hml
```

The recorder opens HML's window briefly, with `XDG_CONFIG_HOME` set to a temp dir so no real profile is read or written.
