# Getting started

From an empty directory to a wimp app that runs natively, in the
browser, and as a bundle for a desk. About fifteen minutes, most of it
compiling.

## 1. Tools

- Rust, stable, with the browser target:

  ```sh
  rustup target add wasm32-unknown-unknown
  ```

- git, and python3 or any other static file server for trying the
  browser version. The app's checkout has to be a git repository: the
  build takes the version from it.
- On Linux, nothing else: wimp opens its windows through Wayland or X11
  and loads their libraries at run time.

## 2. A project

```sh
cargo new hello
cd hello
cargo add --git https://git.int.m11s.de/slaxor/wimp wimp --features winit
```

## 3. A window

A window is a `View`: it handles input and draws itself, and answers
every input with an `Action` for the frontend: draw again, close, move
the window. Replace `src/main.rs`:

```rust
use wimp::app::{Action, View};
use wimp::canvas::Canvas;
use wimp::font::Font;
use wimp::furniture::{self, Extent, Furniture, Layout, Part};
use wimp::input::{Button, Input};
use wimp::keymap::Key;
use wimp::palette::{BLACK, WHITE};

struct Note {
    layout: Layout,
    font: Font,
    text: String,
}

impl View for Note {
    fn handle(&mut self, input: Input) -> Action<Self> {
        match input {
            Input::Resize { w, h } => {
                self.layout = Layout { w, h };
                Action::Redraw
            }
            Input::Char(c) => {
                self.text.push(c);
                Action::Redraw
            }
            Input::Key(stroke) if stroke.key == Key::Backspace => {
                self.text.pop();
                Action::Redraw
            }
            Input::Press { x, y, button: Button::Select } => match self.layout.hit(x, y) {
                Some(Part::Close) => Action::Close,
                Some(Part::Title) => Action::Move,
                Some(Part::Resize) => Action::ResizeDrag,
                _ => Action::None,
            },
            Input::CloseRequest => Action::Close,
            _ => Action::None,
        }
    }

    fn draw(&self, canvas: &mut Canvas) {
        let work = self.layout.work_inner();
        canvas.fill(work, WHITE);
        self.font.draw_str(canvas, work.x + 4, work.y + 4, &self.text, BLACK);
        let title = self.title();
        let whole = Extent { total: 1, visible: 1, offset: 0 };
        let window = Furniture { title: &title, focused: true, vertical: whole, horizontal: whole };
        furniture::draw(canvas, &self.layout, &self.font, &window);
    }

    fn title(&self) -> String {
        "Note".into()
    }

    fn report(&mut self, message: String) {
        self.text = message;
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let note = Note { layout: Layout { w: 400, h: 300 }, font: Font::spleen(), text: "Type here".into() };
    wimp::frontend::run("hello", (400, 300), vec![note])
}
```

The work area is drawn first, the furniture (title bar, close icon,
scroll bars) around it; `layout.hit` says which part of the furniture a
click is on.

## 4. Natively

```sh
cargo run
```

A window titled Note; type into it, drag it by the title, close it.

## 5. In the browser

The same code, built for the browser by wimp's `scripts/web.sh`. It
installs the wasm-bindgen your Cargo.lock names into `target/tools` the
first time, which takes a few minutes.

```sh
git add -A && git commit -m hello
wimp="$(cargo metadata --format-version 1 | python3 -c 'import json, sys; print(next(p["manifest_path"] for p in json.load(sys.stdin)["packages"] if p["name"] == "wimp").removesuffix("/Cargo.toml"))')"
bash "${wimp}/scripts/web.sh" hello hello
python3 -m http.server --directory target/web
```

Open <http://localhost:8000>: the same window, as a canvas on the page.
Files the app writes go to the browser's storage.

## 6. A bundle

A bundle is the one file a desk installs (see [apps.md](apps.md)). It
needs a name and an icon, in the same files wimp's release scripts read:

```sh
mkdir -p packaging
cat > packaging/release.env <<'EOF'
app=hello
description="A note to type into"
EOF
cat > packaging/icon.svg <<'EOF'
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 34 34" width="34" height="34">
  <rect x="5" y="4" width="24" height="26" fill="#fff8c4" stroke="#000"/>
  <path d="M9 11h16M9 16h16M9 21h10" stroke="#555"/>
</svg>
EOF
echo /dist >> .gitignore
cargo install --git https://git.int.m11s.de/slaxor/wimp cargo-wimp
cargo wimp package
```

`dist/hello-0.1.0.wimp` is the bundle: `tar tzf` shows what is in it.
`release.env` takes more for bundles: `title`, `opens` (filetypes like
`&aff` and extensions like `.json` the app opens) and `wants` (`files`,
`agent`, `network:<host>`).

## 7. Onto a desk

Not yet. Desks do not install bundles so far: that comes with the
hosted frontend, `cargo wimp serve` for a desk on your own computer, and
`cargo wimp push` to any desk ([apps.md](apps.md), Order). This guide
continues there once they exist.

## Next

- `examples/demo.rs` in wimp: every part in one window, with menus, keys
  and dialogue boxes (`just demo`).
- The API documentation, with a guide on its front page: `cargo doc
  --open` in your project, or `just doc` in wimp.
- rsjson, a whole small app: a tree of rows, scrolling, commands from
  keys and menus, the file picker, the clipboard, windows that come back
  after a reload. Its tests (`lib/src/viewer/tests.rs`) show how each
  part is used.
