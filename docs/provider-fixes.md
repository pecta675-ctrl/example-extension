# Provider fixes for the desktop integration

The build matrix in `.github/providers.json` reads each implementation from its own branch. These are the source revisions for the four updated components.

| Component | Source revision | Change |
| --- | --- | --- |
| AniHost | [a935c5b](https://github.com/pecta675-ctrl/example-extension/commit/a935c5b7e6147a88ff822ba15225a874efc225fc) | Return track languages in the server metadata and keep them out of HTTP headers. |
| AniWatch | [0596ced](https://github.com/pecta675-ctrl/example-extension/commit/0596ced77f87cb9e7f9a3bd6a280ceb38aad7a45) | Parse escaped links and URL-safe Base64. Reject iframe-only and mismatched audio results. |
| UniqueStream | [7f10c34](https://github.com/pecta675-ctrl/example-extension/commit/7f10c34a5ce7302b38cddc5b10e516c9a87502ed) | Parse episode JSON, preserve signed URL parameters and reject wrong-language dub fallbacks. |
| WatchAnimeWorld | [4c3d90d](https://github.com/pecta675-ctrl/example-extension/commit/4c3d90d6704276b90f3df56f02bab9d7909428d9) | Handle alternate configuration formatting and missing links while preserving audio metadata. |

To check a revision, check it out in a clean worktree, run `cargo test --lib` and `node scripts/build-wasm.mjs`, then inspect the exports using `wasm-tools component wit scraper/<id>.wasm`. Each module must export `info`, `servers` and `servers-v2`. Fixture tests check response handling. Availability still depends on the title, episode, region and upstream server.
