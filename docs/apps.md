# Apps on any desk

How it fits together; to write an app, start with
[getting-started.md](getting-started.md).

Anyone can conjure up a desk, write an app and push it there. No server
learns about apps: a desk is a static page, an app is one file, and it
is installed by putting that file into the desk.

## Terms

- **Desk**: the desktop page with its help, and optionally the relay for
  shared sessions and pushes. Static files.
- **Bundle**: one `.wimp` file with an app's wasm, its JavaScript glue,
  its icon and a manifest.
- **Host page**: `host.html` on the desk, which runs one app in a
  sandboxed iframe.
- **Broker**: the desk's side of the conversation with an app: files,
  clipboard, Open with, windows, the agent.

## A desk

- `cargo wimp serve`: a desk on `http://localhost:8080`, built into the
  tool, with the app of the current directory installed and rebuilt on
  change.
- `docker run -p 8080:8080 <registry>/riscydesk`: page and relay in one
  image.
- Any static host: the desk's files and, for shared sessions and pushes,
  a relay.

The apps of a desk are no longer part of it. `apps.json` and one pod per
app go away; desk.m11s.de becomes one of these desks.

## The bundle

A gzipped tar, `<name>-<version>.wimp`, with these four files and no
others. A desk reads it with the browser's `DecompressionStream` and a
few lines of tar; `tar xzf` shows it on the command line.

| File | |
|---|---|
| `manifest.json` | what the desk needs to know |
| `app.js`, `app.wasm` | the wasm-bindgen output (`--target web`) |
| `icon.svg` | for the Apps window and the icon bar |

```json
{
  "name": "rsjson",
  "title": "rsjson",
  "version": "0.1.0",
  "description": "A viewer for JSON files: a tree to open and close",
  "opens": [".json"],
  "wants": ["files"]
}
```

`name` is `[a-z][a-z0-9-]*`, unique on a desk; `opens` holds filetypes
(`&aff`) and extensions (`.json`) for Open with; `wants` holds `files`,
`agent` and `network:<host>`.

`cargo wimp package` (crate `cargo-wimp`, `cargo install --path
cargo-wimp` in wimp's checkout) builds it into `dist/`, from what the
application has for the release scripts already: `packaging/release.env`
(`app`, `package`, `description`, and for bundles `title`, `opens`,
`wants`, all optional) and `packaging/icon.svg`. It builds the wasm with
the wasm-bindgen its Cargo.lock names, installed into `target/tools`
when missing, as `scripts/web.sh` does. The same app makes the same
bytes: entries carry no time, owner or mode.

## Installing

- **For me**: drop the bundle on the Apps window, or choose Install.... It
  goes into the desk's IndexedDB in this browser, and only this browser
  has it.
- **For everyone on this desk**: the owner saves it to `/shared/apps/`.
  Every visitor sees it in the Apps window and installs it for themselves
  with one Allow.
- **From the command line**: `cargo wimp push <link>`, see Pushing.

The desk keeps each bundle's SHA-256. Uninstall removes the bundle and
the app's own area; the user's files stay.

## Running

The desk opens `host.html` in an iframe with `sandbox="allow-scripts"`,
without `allow-same-origin`: the app gets an opaque origin, and with it
no cookies, no storage and nothing of the desk. The host page has its
own policy, sent as a header:

```
default-src 'none'; script-src 'self' blob: 'wasm-unsafe-eval';
connect-src 'none'; img-src 'none'; form-action 'none'
```

`connect-src 'none'` is the point: an app may read `/home` and
`/shared`, but it cannot send anything anywhere. Everything goes through
`postMessage` to the broker. An app whose manifest wants
`network:<host>` gets that host added, after asking.

The desk passes the bundle's bytes in; the host page imports the glue
from a `blob:` URL and instantiates the wasm.

### The hosted frontend

wimp gets a third frontend beside `native` and `web`: `hosted`. The app
keeps its views and draws into its pixel buffers as now. Instead of
winit and softbuffer:

- **Windows**: the app sends each frame as a transferred `ArrayBuffer`
  with the window's size; the desk shows it in a canvas of its own window
  frame, moves, raises and closes it. One app instance keeps all its
  windows, so documents shared between windows stay shared.
- **Input**: the desk sends pointer, key, focus and resize events of the
  app's windows to the iframe.
- **Files**: `wimp::store` asks the broker. `/home` and `/shared` are the
  user's, after Allow; `/apps/<name>/` is the app's own area, in the
  desk's IndexedDB, always there.
- **Clipboard, Open with, file picker uploads**: through the broker.
- **The agent**: through the broker. The iframe's `Origin: null` would
  make every app the same page to the agent, so the broker connects
  instead and names desk and app; the agent asks for "desk.m11s.de /
  rsscore".
- **Sessions**: snapshots go to the broker, which keeps them with the
  desk's session and passes them back after a reload.

Apps do not change: `wimp::frontend::run` picks `hosted` when it runs in
a host page.

## Allow

The first start of an app asks, once per user and app:

> rsjson wants to read and change your files in /home and /shared.
> It cannot send anything off this computer.

`agent` adds "run programs on your computer through wimp-agent, which
asks you itself"; `network:<host>` adds "send data to <host>". An app
installed for everyone still asks every visitor. A new version that
wants more asks again; one that wants the same does not.

## Pushing

The desk's Apps window offers **Accept a push**: it opens a pairing on
the relay and shows a link, `https://<desk>/push#<id>.<key>`, with the
key in the fragment as for shared sessions. `cargo wimp push <link>`
seals the bundle with the key and sends it through the relay; the desk
opens it, shows the manifest and installs it after OK. The relay sees
sealed bytes only, and the pairing ends after one bundle or ten
minutes.

## What changes where

| Where | What |
|---|---|
| wimp | the `hosted` frontend; `wimp::store` over the broker |
| wimp `desktop/` | Apps window from installed bundles, Install..., Accept a push, broker, window frames for hosted apps, `host.html` |
| wimp `relay/` | pairings for pushes (as sessions, one message) |
| new crate `cargo-wimp` | `new`, `serve`, `package`, `push` |
| nginx image | the host page's policy; the desk's own policy adds `frame-src 'self'` |
| mpk8s | the desk only, no app pods |

## Order

1. Bundle and `cargo wimp package`: done; rsjson's bundle starts in
   Chromium from the bundle's bytes, read with the browser's own gzip.
2. The `hosted` frontend and `host.html` with windows, input and the
   app's own area; `cargo wimp serve`.
3. The broker for `/home`, `/shared`, clipboard, Open with; Allow.
4. Install for everyone, push, the agent through the broker.
5. The riscydesk image.
6. The tutorial, from nothing to a push.

## Tried

In Chromium (December 2026), a host page under the policy above, in an
iframe with `sandbox="allow-scripts"`:

| | |
|---|---|
| `self.origin` | `null` |
| `localStorage`, `indexedDB` | `SecurityError` |
| glue imported from a `blob:` URL, wasm from bytes | works |
| `'self'` for the host page's own script | matches, despite the opaque origin |
| `fetch` to the desk | blocked by `connect-src 'none'` |
| 60 frames of 1280×800 as transferred buffers | 4 ms in all |

Still to try in Firefox.
