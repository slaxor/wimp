// SPDX-License-Identifier: GPL-3.0-only
// The desktop: an icon bar and an Apps window with the applications
// listed in apps.json, each served from its own directory (/rsdraw/,
// /rstext/, ...) with its icon there as icon.svg. The Apps icon on the
// left of the bar opens the Apps window; a double click in it starts an
// application, which then shows on the right of the bar, where a click
// asks it for another window. Applications that kept windows before the
// page reloaded start by themselves and bring them back. On a shared
// session's page (/<id>#<key>) every application starts, to show the
// owner's windows. An application asks for another to open a file with
// a wimp-run event, {app, path}: the page starts that one if needed and
// passes the path on as wimp-open. The Help icon on the far right opens
// the help, the page's <template id="help">; it never opens by itself,
// and its label is lit only until the first visit opened it.

const LAUNCH_EVENT = "wimp-launch";
const RUN_EVENT = "wimp-run";
const OPEN_EVENT = "wimp-open";
const SESSION = "wimp:session:";
const SHARED_SESSION = /^\/[A-Za-z0-9_-]{43}$/;
const HELP_SEEN = "wimp:help-seen";
const started = new Map();

async function applications() {
  const answer = await fetch("apps.json", { cache: "no-cache" });
  if (!answer.ok) {
    throw new Error(`apps.json: ${answer.status} ${answer.statusText}`);
  }
  return answer.json();
}

function element(tag, className) {
  const made = document.createElement(tag);
  made.className = className;
  return made;
}

// The application's icon.svg; its initial while that does not load.
function sprite(app) {
  const image = element("img", "sprite");
  image.src = `${app.name}/icon.svg`;
  image.alt = "";
  image.addEventListener("error", () => {
    const letter = element("span", "sprite letter");
    letter.textContent = app.title.slice(0, 1).toUpperCase();
    image.replaceWith(letter);
  });
  return image;
}

function icon(sprite, title, hint) {
  const button = element("button", "icon");
  const label = element("span", "label");
  button.title = hint;
  label.textContent = title;
  button.append(sprite, label);
  return button;
}

// Asks a running application for a window, or starts it.
async function launch(app) {
  if (started.has(app.name)) {
    document.dispatchEvent(new CustomEvent(LAUNCH_EVENT, { detail: app.name }));
    return;
  }
  await start(app);
}

// Imports the application's start.js, which returns once it listens,
// with its icon on the bar meanwhile and from then on.
async function start(app) {
  const button = icon(sprite(app), app.title, `New ${app.title} window`);
  button.classList.add("starting");
  button.addEventListener("click", () => launch(app));
  document.getElementById("running").append(button);
  const loading = import(`./${app.name}/start.js`);
  started.set(app.name, loading);
  try {
    await loading;
  } catch (error) {
    started.delete(app.name);
    button.remove();
    console.error(`${app.title}: ${error}`);
  } finally {
    button.classList.remove("starting");
  }
}

function keptWindows(app) {
  try {
    return localStorage.getItem(SESSION + app.name) !== null;
  } catch (error) {
    console.error(`${app.title}: ${error}`);
    return false;
  }
}

// Above every window of the applications, which stack by z-index.
function raise(win) {
  const tops = [...document.querySelectorAll("canvas")].map((c) => Number(c.style.zIndex) || 0);
  win.style.zIndex = String(Math.max(0, ...tops) + 1);
}

// Moves `win` with the pointer while it holds `handle`.
function draggable(win, handle) {
  handle.addEventListener("pointerdown", (down) => {
    if (down.target !== handle) {
      return;
    }
    const grab = { x: down.clientX - win.offsetLeft, y: down.clientY - win.offsetTop };
    const follow = (move) => {
      win.style.left = `${move.clientX - grab.x}px`;
      win.style.top = `${move.clientY - grab.y}px`;
    };
    handle.setPointerCapture(down.pointerId);
    handle.addEventListener("pointermove", follow);
    handle.addEventListener("lostpointercapture", () => handle.removeEventListener("pointermove", follow), {
      once: true,
    });
  });
}

// A window of the page's own, hidden: a title bar that moves it, with a
// close icon; `work` is for its contents.
function pageWindow(heading) {
  const win = element("section", "window");
  const title = element("header", "title");
  const close = element("button", "close");
  const name = element("span", "name");
  const work = element("div", "work");
  win.hidden = true;
  close.title = "Close";
  name.textContent = heading;
  title.append(close, name);
  win.append(title, work);
  close.addEventListener("click", () => (win.hidden = true));
  win.addEventListener("pointerdown", () => raise(win));
  draggable(win, title);
  return { win, work };
}

function show(win) {
  win.hidden = false;
  raise(win);
}

// The Apps window: a Select click picks an icon, a double click starts
// its application.
function appsWindow(apps) {
  const { win, work } = pageWindow("Apps");
  for (const app of apps) {
    const button = icon(sprite(app), app.title, `Double click: start ${app.title}`);
    button.addEventListener("click", () => {
      work.querySelectorAll(".selected").forEach((b) => b.classList.remove("selected"));
      button.classList.add("selected");
    });
    button.addEventListener("dblclick", () => launch(app));
    work.append(button);
  }
  return win;
}

function helpWindow() {
  const { win, work } = pageWindow("Help");
  win.classList.add("help");
  work.append(document.getElementById("help").content.cloneNode(true));
  return win;
}

function seen() {
  try {
    return localStorage.getItem(HELP_SEEN) !== null;
  } catch {
    return true;
  }
}

function noteSeen() {
  try {
    localStorage.setItem(HELP_SEEN, "1");
  } catch {
    return false;
  }
  return true;
}

function helpIcon(win) {
  const image = element("img", "sprite");
  image.src = "help.svg";
  image.alt = "";
  const button = icon(image, "Help", "How, why and who");
  button.classList.toggle("selected", !seen());
  button.addEventListener("click", () => {
    button.classList.remove("selected");
    noteSeen();
    show(win);
  });
  return button;
}

function appsIcon(win) {
  const image = element("img", "sprite");
  image.src = "apps.svg";
  image.alt = "";
  const button = icon(image, "Apps", "Open the Apps window");
  button.addEventListener("click", () => show(win));
  return button;
}

// Cancels the event when it names an application of this page, which
// tells the sender it arrived; the file opens once the application runs.
function listenForRun(apps) {
  document.addEventListener(RUN_EVENT, (event) => {
    const app = apps.find((a) => a.name === event.detail.app);
    if (!app) {
      return;
    }
    event.preventDefault();
    if (!started.has(app.name)) {
      start(app);
    }
    started
      .get(app.name)
      .then(() => document.dispatchEvent(new CustomEvent(OPEN_EVENT, { detail: event.detail })));
  });
}

const bar = document.getElementById("iconbar");
try {
  const apps = await applications();
  const win = appsWindow(apps);
  const help = helpWindow();
  const running = element("div", "running");
  running.id = "running";
  document.body.append(win, help);
  bar.append(appsIcon(win), running, helpIcon(help));
  listenForRun(apps);
  const guest = SHARED_SESSION.test(location.pathname) && location.hash.length > 1;
  apps.filter((app) => guest || keptWindows(app)).forEach(start);
} catch (error) {
  bar.textContent = String(error);
}
