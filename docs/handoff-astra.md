# Handoff → Astra

Everything needed to own, build, debug and extend the AniLife provider modules.

---

## 1. Repository

```
https://github.com/pecta675-ctrl/example-extension
```

Branch of record: `main` @ `fce042b` (2026-12-03).

This repo produces small Rust `.wasm` **components** that the AniLife host
(`wasmtime4j`) loads as provider extensions. It does **not** contain the Kotlin app.

Local working copy used for this handoff:

```
C:\Users\Ash'hadhu\Downloads\Open code\TESTT\example-extension
```

---

## 2. What it is (and what it was)

The modules used to be JavaScript built with `@bytecodealliance/componentize-js`.
That embedded StarlingMonkey, produced ~12 MB components, and imported `wasi:http`,
which crashed the host. Everything has since been ported to Rust:

| | Before | Now |
|---|---|---|
| Runtime | StarlingMonkey JS engine | native Rust |
| Size | 11.8–12.1 MB | **67 KB – 116 KB** |
| Imports | `wasi:http`, `wasi:sockets`, ... | only `anilili:provider` |
| Target | `wasm32-wasip2` | `wasm32-unknown-unknown` + `wasm-tools component new` |

No `componentize-js`, no `package.json`, no `node_modules` in the build path.

---

## 3. ABI (`wit/provider.wit`)

```wit
package anilili:provider@1.0.0;

interface types {
    record query {
        anilist-id: u32,
        mal-id: option<u32>,
        titles: list<string>,
        episode: f64,
        dub: bool,
        language: option<string>,
        fallback-language: option<string>,
    }

    record media-stream {
        url: string,
        quality: option<string>,
        format: string,          // "hls" | "mp4" | "embed"
    }

    record server {
        name: string,
        dub: bool,
        headers: list<tuple<string, string>>,
        streams: list<media-stream>,
    }

    record server-v2 {
        name: string,
        dub: bool,
        headers: list<tuple<string, string>>,
        streams: list<media-stream>,
        language: option<string>,   // BCP-47 primary tag: hi, ta, te, bn, ml, en, ja
        audio-kind: option<string>, // "original" | "dub" | "multi"
    }

    record provider-info { name: string, hosts: list<string> }

    record request {
        method: string,
        url: string,
        headers: list<tuple<string, string>>,
        body: option<list<u8>>,
    }

    record response {
        status: u16,
        headers: list<tuple<string, string>>,
        body: list<u8>,
    }
}

interface host {
    use types.{request, response};
    http: func(request: request) -> result<response, string>;
    browser-fetch: func(origin: string, request: request) -> result<response, string>;
    log: func(message: string);
    cache-get: func(key: string) -> option<string>;
    cache-set: func(key: string, value: string, ttl: u32);
}

world provider {
    use types.{query, server, server-v2, provider-info};
    import host;
    export info: func() -> provider-info;
    export servers: func(query: query) -> result<list<server>, string>;
    export servers-v2: func(query: query) -> result<list<server-v2>, string>;
}
```

### Rules that must hold

1. `language` is a lowercase BCP-47 primary tag. Never guess; emit `None` if unknown.
2. `dub = true` only for non-original audio. English/Japanese originals are `dub = false`.
3. `name` is display-only. The host never parses it for language.
4. `audio-kind` is `original`, `dub`, or `multi`.
5. One server per audio track; original first, then alphabetical by language.
6. Missing player URL → log it, omit that track, do not emit a placeholder.
7. **Never emit an HTML page as a stream.** `format = "embed"` is only for player iframes,
   and page paths (`/title/`, `/watch/`, `/anime/`, `/series/`) must be dropped.

### Breaking-change warning

`query` gained `language` and `fallback-language`. A component built against the older
5-field query **cannot** be loaded by a host that sends 7 fields — even though `servers`
keeps its old shape. All installed modules must be replaced together.

---

## 4. Build

Two commands, from the repo root.

```bash
cargo test --lib          # unit tests for the engine / extraction
node scripts/build-wasm.mjs
```

`scripts/build-wasm.mjs` does, in order:

1. `cargo build --release --target wasm32-unknown-unknown`
2. `wasm-tools component embed --world provider wit <core> -o embedded.wasm`
3. `wasm-tools component new embedded.wasm -o component.wasm`
4. `wasm-tools validate component.wasm`
5. asserts the component does **not** import `wasi:http` or `wasi:sockets`
6. copies to `scraper/<provider.json id>.wasm` and prints the size

Requirements:

- Rust with `wasm32-unknown-unknown` (`rustup target add wasm32-unknown-unknown`)
- `wasm-tools` on `PATH`, or `WASM_TOOLS` pointing at the binary. CI pins **1.263.0**.

Output name comes from `scraper/src/provider.json` → `"id"`. The crate name must be
`<id>-provider` so cargo emits `<id>_provider.wasm`.

Release profile (`Cargo.toml`):

```toml
[profile.release]
opt-level = "s"
lto = true
codegen-units = 1
strip = true
panic = "abort"
```

Only dependency: `wit-bindgen = "0.41"`. No `regex`, no `serde_json` — the config reader
and all HTML matching are hand-written string code.

---

## 5. Repo layout

| Path | Purpose |
|---|---|
| `wit/provider.wit` | **The ABI.** Single source of truth for the Rust build. |
| `src/lib.rs` | WIT glue. Implements `info`, `servers`, `servers-v2` by delegating to `scraper`. |
| `src/scraper.rs` | Provider logic. Generic config-driven engine on `main`; per-provider custom code on provider branches. |
| `Cargo.toml` | `crate-type = ["cdylib"]`, `wit-bindgen`, release profile. |
| `scripts/build-wasm.mjs` | Build + validate + size/import budget. |
| `.github/providers.json` | **The manifest.** `[{ "provider": "...", "branch": "..." }]`, 28 entries. Drives CI. |
| `.github/workflows/build-all.yml` | Build matrix, raw artifacts, combined ZIP. |
| `.github/scripts/package-providers.py` | Pins branch SHAs for the matrix; packs the ZIP. |
| `.github/scripts/test_packaging.py` | 10 unit tests for the packer. Run in CI before any build. |
| `providers/providers.json` | Config catalogue for all providers (reference copy). |
| `scraper/src/provider.json` | **Per-branch** config. `id` drives the output filename. |
| `scraper/wit/provider.wit` | Legacy JS ABI copy. Unused by the Rust build; safe to ignore. |
| `scraper/index.js`, `scraper/build.mjs` | Legacy JS leftovers on some branches. Not built. |
| `docs/multi-dub-handoff.md` | Host-side multi-language design notes. |
| `build.sh` | Convenience wrapper. |

`.gitignore` excludes `target/`, `Cargo.lock`, `scraper/*.wasm`, `scraper/node_modules`,
`scraper/package-lock.json`, `scraper/.verify/`, `.github/scripts/__pycache__/`.
**Built wasm is never committed.**

---

## 6. Providers (28)

Every provider is its own branch; `main` is not a provider.

| # | Provider | Branch | Size | Extraction |
|---|---|---|---|---|
| 1 | animekhor | `feat/provider-animekhor` | 116,221 | `?s=` → `/anime/` → base64 `<option>` iframes |
| 2 | animexin | `feat/provider-animexin` | 116,133 | `?s=` → `/anime/` → Dailymotion iframe + base64 options |
| 3 | animeonline | `add-animeonline-provider` | 114,089 | `?s=` → `/online/` → iframe → HLS derive |
| 4 | animesalt | `add-animesalt-provider` | 113,937 | `?s=` → series → ravok |
| 5 | aniwaves | `add-animewaves-provider` | 113,921 | `/filter?keyword=` → `/watch/` |
| 6 | jkanime | `add-jkanime-provider` | 113,929 | `/directorio?q=` → jkplayer iframe |
| 7 | latanime | `add-latanime-provider` | 113,873 | `?s=` → `/ver/` → mp4upload |
| 8 | watchanimeworld | `feat/provider-watchanimeworld` | 82,880 | `/series/` → `/episode/` → `/dub-player/` **7 audio tracks** |
| 9 | uniquestream | `feat/provider-uniquestream` | 87,636 | `/api/v1/search?query=` → media/dash → **fresh signed HLS** |
| 10 | verani | `verani-me` | 113,905 | `?s=` → series → zilla player |
| 11 | anihost | `feat/provider-anihost` | 68,583 | `/search?q=` → `/watch/` → `edge.anihosts.xyz/v/{o}/{e}/{sub,dub}.m3u8` |
| 12 | aniwatch | `feat/provider-aniwatch` | 67,558 | `?s=` → episode → `data-hash` base64 → player page |
| 13 | animeidhentai | `feat/provider-animeidhentai` | 114,041 | `/api/search?q=` → embedUrl |
| 14 | ehentai | `feat/provider-ehentai` | 113,849 | gallery site — images only, returns `[]` |
| 15 | gotaku | `feat/provider-gotaku` | 116,260 | `/api/v1/titles?q=` → **always `[]`** (see caveats) |
| 16 | hanime | `feat/provider-hanime` | 114,025 | guest `search_hvs` → page HLS if exposed |
| 17 | hentaiastra | `feat/provider-hentaiastra` | 114,009 | `?s=` → `?watch=1` → `data-watch` |
| 18 | hentaigasm | `feat/provider-hentaigasm` | 113,913 | `?s=` → JWPlayer `file:` |
| 19 | hentaihand | `feat/provider-hentaihand` | 113,897 | `/en/search?q=` (Cloudflare) |
| 20 | hentaihaven | `feat/provider-hentaihaven` | 113,921 | `/search/?q=` → VideoObject `contentUrl` |
| 21 | hentaimoon | `feat/provider-hentaimoon` | 113,873 | `/search/{q}/` → KVS `video_url` |
| 22 | hentaiv | `feat/provider-hentaiv` | 113,849 | `/search?q=` |
| 23 | hentaiworld | `feat/provider-hentaiworld` | 113,921 | `/search?q=` → `hlsUrl`/`mp4Url` |
| 24 | juro | `feat/provider-juro` | 113,833 | `/api/adult/search?q=` |
| 25 | kototv | `feat/provider-kototv` | 72,297 | `?query=` → `player.kototv.to/embed/{id}/{sub,dub}` → **`__P` decode → HLS** |
| 26 | lampac | `feat/provider-lampac` | 113,841 | `/lite/sisi?title=` |
| 27 | rokuhentai | `feat/provider-rokuhentai` | 113,993 | manga gallery — returns `[]` |
| 28 | watchhentai | `feat/provider-watchhentai` | 113,881 | `?s=` → lazy player URLs → JSON-LD |

Sizes are the local release builds and match published CI artifacts.

---

## 7. CI

`.github/workflows/build-all.yml`

- Triggers: push to `main`, `workflow_dispatch`.
- **`providers` job** — runs the packer unit tests, then resolves each manifest branch to a
  commit SHA (`origin/<branch>`) and emits the matrix. Pinning matters: a branch moving
  mid-run cannot mix revisions.
- **`build` job** — matrix over 28 providers, `max-parallel: 4`. Installs
  `dtolnay/rust-toolchain@stable` + `wasm32-unknown-unknown`, `Swatinem/rust-cache@v2`,
  downloads `wasm-tools` 1.263.0, then `cargo test --lib` → `node scripts/build-wasm.mjs` →
  size/import assertion → `upload-artifact@v7` with `archive: false`.
- **`bundle` job** — downloads all raw wasm, `package-providers.py` validates exactly one
  file per provider, writes `all-providers.zip` (flat, no nesting), uploads with
  `archive: false`.

### Downloading

Artifacts are **raw** files, not zips, so `gh run download` fails on them
(it unconditionally unzips). Use:

```bash
gh api repos/pecta675-ctrl/example-extension/actions/artifacts/<artifact-id>/zip > provider.wasm
```

or the Actions UI, or the combined `all-providers.zip`.

**Artifacts expire after 7 days.** The last run was 2026-12-03, so its artifacts are gone.
To refresh:

```bash
gh workflow run build-all.yml --repo pecta675-ctrl/example-extension --ref main
```

---

## 8. Adding a provider

1. `git checkout main && git checkout -b feat/provider-<name>`
2. Write `scraper/src/provider.json` with `"id": "<name>"`.
3. If the generic engine fits: set `base`, `search`, `pages`, `hosts` (see `main`'s
   `src/scraper.rs`). If not: replace `src/scraper.rs` with custom code.
4. `Cargo.toml`: `name = "<name>-provider"`.
5. `cargo test --lib && node scripts/build-wasm.mjs` → expect `scraper/<name>.wasm`.
6. Add `{ "provider": "<name>", "branch": "feat/provider-<name>" }` to `.github/providers.json`.
7. Commit, push the branch, **merge to `main`** (the manifest lives on `main`; CI reads it there).
8. Re-run the workflow.

Branches must be cut from an up-to-date `main`. A stale base silently ships the wrong
scraper and the wrong crate name — this already happened once with `uniquestream`.

---

## 9. Caveats / known gaps

**gotaku** — the episode payload is AES-GCM encrypted; the key is HKDF-derived with an
obfuscated info string that was not recovered. The provider returns `[]` by design. The
`/title/{id}` URL it used to emit was a provider bug, now fixed and guarded.

**hanime** — search works via `guest.freeanimehentai.net/api/v11/search_hvs`; playback needs
a WASM-signed `x-signature` handshake, so streams are usually unavailable.

**rokuhentai, e-hentai** — gallery/manga sites with no video. They return `[]`.

**hentaihand, hentaiv, hentaihaven** — Cloudflare; `browser-fetch` is tried first.

**animesalt, aniwaves, jkanime, latanime, verani, animeonline** — originally bespoke JS
(ravok POST, zephyrix API, zilla parsing). They now run through the generic engine, so
fidelity is lower than the JS originals for those specific flows.

**kototv** — `window.__P` is `base64 → XOR("otaku-embed-v1") → UTF-8 → JSON`; the decoded
`src` is a direct HLS URL. Sub/dub are separate playlists.

**anihost** — no obfuscation; the player builds `edge.anihosts.xyz/v/{owner}/{ep}/{sub,dub}.m3u8`.

**uniquestream** — a 403 means the signature expired, not missing headers. Always call
`/api/v1/episode/{id}/media/dash/{locale}` per request.

**watchanimeworld** — `/dub-player/t/{id}/` exposes `CONFIG.ready` (hin, tam, tel, ben, mal,
eng, jpn). Mapping to BCP-47: `hin→hi, tam→ta, tel→te, ben→bn, mal→ml, eng→en, jpn→ja`.

**aniwatch** — search returns episode pages directly (not series), and `data-hash` is base64
of the player URL. Not a direct media file.

**not built** — `aniflix.uno` has a clean API but streams resolve client-side per server
(`flixcloud.cc/api/m3u8/{objectid}`). `animesuge.cz` only exposes a download mapper.

---

## 10. Local verification

```powershell
# toolchain
rustup target add wasm32-unknown-unknown

# set wasm-tools (Windows path used here)
$env:WASM_TOOLS = "$env:LOCALAPPDATA\wasm-tools\wasm-tools-1.263.0-x86_64-windows\wasm-tools.exe"

cargo test --lib
node scripts/build-wasm.mjs

# inspect imports
& $env:WASM_TOOLS component wit scraper\<id>.wasm
```

Expected: only `anilili:provider/types` and `anilili:provider/host` imports, no `wasi:*`,
size under 500 KB (budget enforced by the script).

---

## 11. Gotchas

1. **`provider.json` `id` names the output file.** A mismatch produces the wrong wasm name
   and CI fails the "exactly one component" check.
2. **Two WITs exist.** Root `wit/provider.wit` is used; `scraper/wit/provider.wit` is dead
   legacy. Do not edit the scraper copy expecting an effect.
3. **`main` is not a provider.** It holds the generic kit. Custom scrapers live only on
   their branches.
4. **Merging custom-scraper branches conflicts on `src/scraper.rs`.** Resolve by restoring
   the generic kit on `main` (`git checkout <generic-branch> -- src/scraper.rs`).
5. **Rust test fixtures constructing `Query` must include `language` and
   `fallback_language`.**
6. **CI pins branch SHAs at run start.** Re-run after pushing a branch, otherwise the job
   builds the previous revision.
7. **`archive: false` is deliberate.** Removing it re-introduces per-provider ZIPs.

---

## 12. Contact points

- Repository: https://github.com/pecta675-ctrl/example-extension
- Workflow: https://github.com/pecta675-ctrl/example-extension/actions/workflows/build-all.yml
- Multi-language design notes: `docs/multi-dub-handoff.md`
- Manifest: `.github/providers.json`
