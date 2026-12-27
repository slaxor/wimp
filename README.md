# wimp

A RISC OS look-and-feel toolkit for small Rust applications, shared by
[rstext](https://github.com/slaxor/rstext),
[rsdraw](https://github.com/slaxor/rsdraw) and rsscore. Applications
draw everything in software into a `0x00RRGGBB` buffer; wimp provides
the window furniture, menus, dialogue boxes, a file picker and, with
the `winit` feature, the windows themselves, natively and in the
browser.

![The demo: furniture, a text field, the Wimp palette, menus with
shortcuts, help in the status line](assets/demo.png)

```toml
wimp = { git = "https://github.com/slaxor/wimp", features = ["winit"] }
```

On [crates.io](https://crates.io/crates/riscwimp) the name wimp belongs to
another project. The package is called riscwimp there, but it is the same
`use wimp::`:

```toml
wimp = { package = "riscwimp", version = "1.1.0", features = ["winit"] }
```

## Getting started

[docs/getting-started.md](docs/getting-started.md) goes from an empty
directory to an app that runs natively, in the browser and as a bundle
for a desk ([docs/apps.md](docs/apps.md)). In wimp's own checkout:

```sh
just demo       # examples/demo.rs: every part of wimp in one window
just demo-web   # the same in the browser, on http://localhost:8000
just doc        # the API documentation, with a guide and examples
```

`examples/demo.rs` is the place to start reading: a complete
application in about 700 lines. The guide on the crate's front page
(`just doc`) explains the pieces and how they fit together; every
module starts with an example that runs as a test.

| Module | What it is |
|---|---|
| `canvas`, `palette`, `font` | Drawing: rectangles, bevels, the Wimp colours, Spleen bitmap text (BSD-2, see [assets/LICENSE.spleen](./assets/LICENSE.spleen)) |
| `furniture` | Back, close and toggle icons, title bar, scroll bars, resize icon |
| `app`, `frontend` (feature `winit`) | A `View` per window and the event loop that runs them |
| `input`, `keymap`, `command` | Mouse and keys; `Keys` files binding keys to `NAME "arg":NAME` commands |
| `menus`, `popups`, `menu` | `Menus` files, cascading menus on the Menu button |
| `dialog`, `button`, `field`, `filepicker` | A box with buttons, buttons alone, a text field with a caret, Open and Save |
| `crash` (feature `winit`) | A window offering to send a report when the program panics |
| `store`, `filetype`, `clipboard`, `time` | Files, `,xxx` filetypes, clipboard and clock, natively and in the browser |
| `program` | Programs on the user's computer, run in the background |
| `snapshot`, `share` | Windows kept across reloads, sessions shared with others |

## In the browser

Built for `wasm32-unknown-unknown`, windows are canvases on the page,
moved, raised and sent back by their furniture as on the desktop, and
`store` keeps files in the browser's local storage (a few MB), under
`/home`. An upload field above the windows, or dropping files on the
page, puts files there; `store::download` hands a saved file out as a
download. Applications build their page with wimp's `scripts/web.sh`
(which also builds examples) and publish it as an nginx image with
`image/push.sh` (unprivileged, port 8080, a Content Security Policy
that allows the page's own code, `wimp-agent` on the user's computer and,
through `CONNECT_SRC`, the shared space's server); see Releases.

The desktop's Help icon, on the right of the icon bar, opens a short
help: how to use it, why it exists, who to ask. It never opens by
itself; its label is lit until it was opened once. The text is the
`<template id="help">` in `desktop/index.html`.

On touch screens, fingers stand in for the three buttons and the
wheel: a tap is Select (two taps a double click), a finger moving drags
with Select, a finger held still for half a second is Menu, two fingers
tapping are Adjust, two fingers moving turn the wheel. A keyboard
button at the bottom right brings up the soft keyboard; what is typed
goes to the window last focused. Natively, touch screens work the same.

Applications started with `frontend::run_restoring` get their windows
back after the page reloads: a second after a change, what each view's
`View::snapshot` gives (`snapshot::Document` for a window on a file,
unsaved changes included) goes to local storage with the window's
place and size.

### Desktop

`desktop/` is riscydesk, a page with an icon bar: one icon per application
in its `apps.json`, each served from its own directory (`/rsdraw/`,
...). A click loads the application; once it runs, a click asks it for
a new window (`View::new_window`). Applications that kept windows start
by themselves when the page loads. The applications share the page, so
they share local storage, the clipboard and the mounts, and their
windows stack among each other. `just desktop` tries it with the demo;
the CI pushes the page as `<owner>/desktop-web` to Gitea's registry on
a version tag, with `apps.json` meant to come from the deployment.

One application hands another a file with `frontend::open_with(app,
path)`, as rsfiler does on a double click: natively it runs `app
path`; on the desktop page the page starts `app` if it does not run yet
and the file reaches its `View::open_file`. Within one application a
drag let go over another of its windows reaches that window's
`View::drop_from`: in the browser, on X11, and on Wayland under sway.

### Releases

An application's CI builds everything a release has on every push to
master, so that the pipeline is tried before a tag, and publishes it on
a version tag. With wimp's scripts, found through Cargo, in the ci shell
of its flake (which takes the tools from wimp's:
`wimp.lib.ciPackages pkgs`):

- `scripts/release.sh` puts into `dist/` archives for Linux
  (x86_64, aarch64) and Windows, .deb, .rpm and Arch packages, a
  Windows installer, the web page and SHA256SUMS. The application
  describes itself in `packaging/release.env`; the script's header
  says what goes there.
- `scripts/gitea-release.sh <tag> dist/*` puts them on the Gitea
  release of the tag.
- `scripts/github-release.sh <tag> dist/*` puts the same files on the
  release of the GitHub mirror, and the tag with them.
- `scripts/gitea-push.sh <app>-web <wimp>/image/push.sh target/web`
  pushes the page as an image to Gitea's registry: as the version and
  `latest` for a tag, as `:master` for master.
- `scripts/testing-rollout.sh <app>` restarts the application in the
  testing deployment, which follows `:master`.

```yaml
  release:
    if: github.event_name == 'push'
    needs: [test]
    runs-on: nix
    env:
      CRASH_REPORTS_ENDPOINT: ${{ vars.CRASH_REPORTS_ENDPOINT }}
      CRASH_REPORTS_BUCKET: ${{ vars.CRASH_REPORTS_BUCKET }}
      CRASH_REPORTS_KEY_ID: ${{ vars.CRASH_REPORTS_KEY_ID }}
      CRASH_REPORTS_SECRET: ${{ secrets.CRASH_REPORTS_SECRET }}
      RELEASE_TOKEN: ${{ github.token }}
      REGISTRY_TOKEN: ${{ secrets.REGISTRY_TOKEN }}
    steps:
      - uses: actions/checkout@v4
        with:
          fetch-depth: 0
      - run: |
          wimp="$(cargo metadata --format-version 1 --locked \
            | jq -r '.packages[] | select(.name == "wimp") | .manifest_path')"
          echo "WIMP=${wimp%/Cargo.toml}" >> "${GITHUB_ENV}"
      - run: bash "${WIMP}/scripts/release.sh"
      - if: startsWith(github.ref, 'refs/tags/v')
        run: bash "${WIMP}/scripts/gitea-release.sh" "${GITHUB_REF_NAME}" dist/*
      - run: bash "${WIMP}/scripts/gitea-push.sh" <app>-web "${WIMP}/image/push.sh" target/web
      - if: github.ref == 'refs/heads/master'
        run: bash "${WIMP}/scripts/testing-rollout.sh" <app>
        env:
          TESTING_KUBECONFIG: ${{ secrets.TESTING_KUBECONFIG }}
      - if: startsWith(github.ref, 'refs/tags/v') && vars.MIRROR != ''
        run: bash "${WIMP}/scripts/github-release.sh" "${GITHUB_REF_NAME}" dist/*
        env:
          MIRROR: ${{ vars.MIRROR }}
          MIRROR_TOKEN: ${{ secrets.MIRROR_TOKEN }}
```

`REGISTRY_TOKEN` is a token that may write packages, a secret like
`CRASH_REPORTS_SECRET`; the job's own token may only write releases.
`TESTING_KUBECONFIG` is a kubeconfig for the testing namespace whose
account may only restart deployments there.

A repository with a mirror on GitHub names it in the Actions variable
`MIRROR`, `slaxor/rsdraw` say; without that nothing goes there.
`MIRROR_TOKEN` is a secret with a fine-grained GitHub token for the
mirrors that may write Contents.

### Shared sessions

On a desktop page, Share in the bar shows a link,
`https://<host>/<id>#<key>`. Whoever opens it sees the owner's windows
of every application started with `run_restoring` and can edit them,
while the owner's page is open; Stop sharing ends it, New link ends it
for everyone who has the old link.

The owner's browser stays the authority and the only place the data
lives: it takes in the guests' edits in the order they arrive (whole
documents for now, the later edit wins) and sends every window as it
then is to all guests. A window a guest opens or closes, the owner
opens or closes, for everyone. Guests keep nothing when the session
ends. With `wimp:debug` set to `share` in local storage, each
application logs on the console what it sends and hears. All
of it is sealed with AES-256-GCM under the key in the link's fragment,
which browsers never send to a server.

In between is `relay/`, a small server (`wimp-relay`): a WebSocket per
session and application at `/relay/<id>/<app>`, passing sealed frames
between host and guests. It stores nothing, logs no ids, and lets the
guests go when the host leaves; a host proves itself with the secret
whose hash is the id. It goes behind the same host as the desktop page
(an Ingress path `/relay/`); `just desktop` runs it with the page.
The CI pushes it as `<owner>/wimp-relay` to Gitea's registry on a
version tag.

The owner also lends mounts, each as its `share` line in the mount
table says (see Mounts): `ro` to list and read, `wo` to put files in
and see nothing, `rw` for everything, `none` (the default) for nothing.
A guest sees them under their names, covering its own mounts of the
same name while the session lasts. It asks the owner's page for each
directory and gets its entries with URLs signed for five minutes, one
per file and use, and a signed POST form for new files; the contents go
between the guest and the bucket, the owner's keys stay in the owner's
browser. Changed modes go out with the next change of a window; when
the session ends, the guests' lent mounts go, and the URLs run out.
Guests put files in at up to 256 MiB, in one request each.

### Mounts

In the browser, `/home` is local storage, and every other top-level
directory can be a mount: a bucket on an S3 server such as Garage, or
the part of one below a prefix, for everyone who mounts the same
bucket. The mount table is a file, `/home/.config/wimp/mounts`, with
one section per mount:

```ini
[shared]
type = s3
endpoint = https://objs.example.org
bucket = shared
region = garage
access_key = GK31c2f218a2e44f485b94239e
secret_key = b892c0665f0ada8a4755dae98baa3b133590e11dae3bcc1f

[projects]
type = s3
share = ro
endpoint = https://objs.example.org
bucket = shared
prefix = projects
access_key = GK31c2f218a2e44f485b94239e
secret_key = b892c0665f0ada8a4755dae98baa3b133590e11dae3bcc1f
```

The "Mounts" form above the windows connects or forgets one mount,
imports a whole table from a file and exports the table as one, so
that the next browser needs no typing. The table, keys included, stays
in that browser; whoever has the exported file has the keys. Settings
of the single shared space of earlier versions become `/shared` the
first time the table is read. Natively the filesystem mounts what it
mounts.

Requests are signed (SigV4) and synchronous: the page waits while one
runs. Whoever saves last wins. Large files go up in parts and continue
where they stopped. The bucket needs CORS for the page's origin:

```sh
rule() {
  printf '{"AllowedOrigins":["%s"],"AllowedMethods":["GET","PUT","POST","HEAD","DELETE"],"AllowedHeaders":["authorization","x-amz-content-sha256","x-amz-date","content-type"],"ExposeHeaders":["etag"]}' "$1"
}
aws s3api put-bucket-cors --endpoint-url https://objs.example.org --bucket shared \
  --cors-configuration "{\"CORSRules\":[$(rule https://rsdraw.example.org),$(rule https://rstext.example.org)]}"
```

One rule per origin: Garage answers a preflight with all origins of the
matching rule in one header, which browsers reject when there are
several. The headers are named because `*` does not cover
`Authorization`. Garage sends CORS headers only with successful
answers, so a refused key shows in the browser as a CORS error.

## Programs on the user's computer

Some applications need a program: rsscore LilyPond, rsined nmap.
`program::Program` runs one in the background, with files to work on and
files to bring back, and wakes the views when there is news
(`View::woken`). Natively it starts the program. A page cannot; it asks
`wimp-agent`, which the user installs on their own computer:

    page in your browser  <- 127.0.0.1 ->  wimp-agent  ->  lilypond, nmap, ...

Neither code nor data leaves the computer: the agent listens on the
loopback interface only and opens no connections. It runs programs it has
rules for, and asks in a window before a page runs one for the first
time. There is nothing to configure and no key to copy: on Allow the page
gets a key of its own, for that program. Guests of a shared session run
nothing, on their computer or yours. [agent/README.md](./agent/README.md)
has what the user should know, the rules and the files.

An application that needs another program brings a rule for it, in its
package as `/usr/share/wimp/agent.d/<application>`:

```ini
[objdump]
why = to disassemble a program
run = sandboxed
```

`scripts/agent-packages.sh` builds .deb, .rpm and Arch packages; CI puts
them on the desktop page under `/wimp-agent/`, where the page's Programs
panel links to. With Home Manager, `wimp` being this flake, and
LilyPond and nmap from your profile:

```nix
home.packages = [ wimp.packages.x86_64-linux.wimp-agent ];
systemd.user.services.wimp-agent = {
  Unit = {
    Description = "Programs for pages in the browser";
    PartOf = [ "graphical-session.target" ];
    After = [ "graphical-session.target" ];
  };
  Install.WantedBy = [ "graphical-session.target" ];
  Service = {
    ExecStart = lib.getExe wimp.packages.x86_64-linux.wimp-agent;
    Environment = "PATH=/run/wrappers/bin:/etc/profiles/per-user/%u/bin:%h/.nix-profile/bin:/run/current-system/sw/bin";
  };
};
```

It opens a window, so it needs the session's `WAYLAND_DISPLAY` or
`DISPLAY`: sway passes them on with Home Manager's
`wayland.windowManager.sway.systemd.enable`.

## Crash reports

`crash::init` first thing in `main` turns a panic into a window with
the report: message, place, backtrace, the last inputs (typed
characters left out), system. The user can add a line and send it or
not. Natively the program starts itself again for that window; in the
browser the page offers the report when it is loaded again. Reports go
to an S3 bucket as `<app>/<version>/<time>-<id>.txt`.

Where reports go reaches the program when it is built, through the
environment variables `CRASH_REPORTS_ENDPOINT`, `CRASH_REPORTS_BUCKET`,
`CRASH_REPORTS_KEY_ID` and `CRASH_REPORTS_SECRET`
(`wimp::crash_destination!()`). A build missing any of them, a local
one say, keeps the report on disk, says where, and offers nothing. In
Gitea the first three are Actions variables and the last an Actions
secret, set once for the owner of the repositories (user or
organisation settings, Actions) so that every application's CI has
them; the workflow below hands them to the build.

Anyone who has the program can still dig the key out of it: let it
write, not read, and cap the bucket. With Garage:

```sh
garage bucket create crashes
garage bucket set-quotas crashes --max-size 1GiB --max-objects 10000
garage key create crash-reporter
garage bucket allow --write crashes --key crash-reporter
garage bucket info crashes        # the key: write only, no read
```

The browser versions also need CORS on the bucket for their origins,
the same way as for the mounts above, and the page's
`CONNECT_SRC` must allow the endpoint. Read the reports with any S3
client and the admin key, e.g. `aws s3 sync s3://crashes ./crashes`.
Release builds should keep their symbols (`strip = "debuginfo"`), or
backtraces have no function names.

## Build & test

```sh
nix develop
just lint
just test
```

## License

GPL-3.0-only, see [LICENSE](./LICENSE); trademark term and notices in
[NOTICE](./NOTICE).
