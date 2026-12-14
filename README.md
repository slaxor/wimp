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

```toml
wimp = { git = "https://github.com/slaxor/wimp", features = ["winit"] }
```

## In the browser

Built for `wasm32-unknown-unknown`, windows are canvases on the page and
`store` keeps files in the browser's local storage (a few MB), under
`/home`. An upload field above the windows, or dropping files on the
page, puts files there; `store::download` hands a saved file out as a
download. Applications build their page with `scripts/web.sh` and
publish it as an nginx image with the reusable `image.yml` workflow
(`image/`: unprivileged, port 8080, a Content Security Policy that
allows the page's own code and, through `CONNECT_SRC`, the shared
space's server).

### Shared space

The "Shared space" form above the windows makes `/shared` a bucket on
an S3 server such as Garage, for everyone who sets up the same bucket.
The settings, key included, stay in that browser. Requests are signed
(SigV4) and synchronous: the page waits while one runs. Whoever saves
last wins. The bucket needs CORS for the page's origin:

```sh
rule() {
  printf '{"AllowedOrigins":["%s"],"AllowedMethods":["GET","PUT","HEAD","DELETE"],"AllowedHeaders":["authorization","x-amz-content-sha256","x-amz-date"]}' "$1"
}
aws s3api put-bucket-cors --endpoint-url https://objs.example.org --bucket shared \
  --cors-configuration "{\"CORSRules\":[$(rule https://drawplus.example.org),$(rule https://zap.example.org)]}"
```

One rule per origin: Garage answers a preflight with all origins of the
matching rule in one header, which browsers reject when there are
several. The headers are named because `*` does not cover
`Authorization`. Garage sends CORS headers only with successful
answers, so a refused key shows in the browser as a CORS error.

## Build & test

```sh
nix develop
just lint
just test
```

## License

GPLv3, see [LICENSE](./LICENSE).
