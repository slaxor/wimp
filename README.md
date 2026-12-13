# wimp

A RISC OS look-and-feel toolkit for small Rust applications, shared by
[zap](https://github.com/slaxor/zap) and
[drawplus](https://github.com/slaxor/drawplus).

- `canvas`, `palette`, `font` — software rendering into a `0x00RRGGBB`
  buffer, Wimp palette, Spleen bitmap fonts (BSD-2, see
  [assets/LICENSE.spleen](./assets/LICENSE.spleen))
- `furniture` — window back/close/title/toggle, scroll bars, resize icon
- `menus`, `menu`, `popups` — Zap-style `Menus` source files, menu
  drawing, the stack of cascading menus
- `command`, `keymap` — `NAME "arg":NAME` command strings, `Keys` files
- `input` — Select/Menu/Adjust and keyboard input
- `frontend` (feature `winit`) — the event loop, windows, presenting,
  input translation, sway focus, resize drags, config files, clipboard
- `store`, `time` — files and clock, natively and in the browser

## In the browser

Built for `wasm32-unknown-unknown`, windows are canvases on the page and
`store` keeps files in the browser's local storage (a few MB), under
`/home`. An upload field above the windows, or dropping files on the
page, puts files there; `store::download` hands a saved file out as a
download. Applications build their page with `scripts/web.sh` and
publish it with the reusable `pages.yml` workflow, or as an nginx image
with `image.yml` (`image/`: unprivileged, port 8080, a Content Security
Policy that allows the page's own code and, through `CONNECT_SRC`, the
shared space's server).

```toml
wimp = { git = "https://github.com/slaxor/wimp", features = ["winit"] }
```

## Build & test

```sh
nix develop
just lint
just test
```

## License

GPLv3, see [LICENSE](./LICENSE).
