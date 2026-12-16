// The desktop: an icon bar with the applications listed in apps.json,
// each served from its own directory (/drawplus/, /zap/, ...). A click
// on an icon starts the application; once it runs, a click asks it for
// another window. Applications that kept windows before the page
// reloaded start by themselves and bring them back. On a shared
// session's page (/<id>#<key>) every application starts, to show the
// owner's windows. An application asks for another to open a file with
// a wimp-run event, {app, path}: the page starts that one if needed and
// passes the path on as wimp-open.

const LAUNCH_EVENT = "wimp-launch";
const RUN_EVENT = "wimp-run";
const OPEN_EVENT = "wimp-open";
const SESSION = "wimp:session:";
const SHARED_SESSION = /^\/[A-Za-z0-9_-]{43}$/;
const started = new Set();

async function applications() {
  const answer = await fetch("apps.json", { cache: "no-cache" });
  if (!answer.ok) {
    throw new Error(`apps.json: ${answer.status} ${answer.statusText}`);
  }
  return answer.json();
}

function icon(app) {
  const button = document.createElement("button");
  const sprite = document.createElement("span");
  const label = document.createElement("span");
  button.className = "icon";
  button.title = `Start ${app.title}`;
  sprite.className = "sprite";
  sprite.textContent = app.title.slice(0, 1).toUpperCase();
  label.className = "label";
  label.textContent = app.title;
  button.append(sprite, label);
  button.addEventListener("click", () => launch(app, button));
  return button;
}

async function launch(app, button) {
  if (started.has(app.name)) {
    document.dispatchEvent(new CustomEvent(LAUNCH_EVENT, { detail: app.name }));
    return;
  }
  await start(app, button);
}

// Imports the application's start.js, which returns once it listens.
async function start(app, button) {
  started.add(app.name);
  button.classList.add("starting");
  try {
    await import(`./${app.name}/start.js`);
  } catch (error) {
    started.delete(app.name);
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

// Cancels the event when it names an application of this page, which
// tells the sender it arrived; the file opens once the application runs.
function listenForRun(apps, icons) {
  document.addEventListener(RUN_EVENT, (event) => {
    const i = apps.findIndex((app) => app.name === event.detail.app);
    if (i < 0) {
      return;
    }
    event.preventDefault();
    const app = apps[i];
    const ready = started.has(app.name) ? Promise.resolve() : start(app, icons[i]);
    ready.then(() =>
      document.dispatchEvent(new CustomEvent(OPEN_EVENT, { detail: event.detail })),
    );
  });
}

const bar = document.getElementById("iconbar");
try {
  const apps = await applications();
  const icons = apps.map(icon);
  bar.append(...icons);
  listenForRun(apps, icons);
  const guest = SHARED_SESSION.test(location.pathname) && location.hash.length > 1;
  apps.forEach((app, i) => (guest || keptWindows(app)) && launch(app, icons[i]));
} catch (error) {
  bar.textContent = String(error);
}
