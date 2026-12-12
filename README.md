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
- `frontend` (feature `winit`) — windows, presenting, input translation,
  sway focus, resize drags, config files, system clipboard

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
