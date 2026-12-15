// The desktop: an icon bar with the applications listed in apps.json,
// each served from its own directory (/drawplus/, /zap/, ...). A click
// on an icon starts the application; once it runs, a click asks it for
// another window. Applications that kept windows before the page
// reloaded start by themselves and bring them back. On a shared
// session's page (/<id>#<key>) every application starts, to show the
// owner's windows.

const LAUNCH_EVENT = "wimp-launch";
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

const bar = document.getElementById("iconbar");
try {
  const apps = await applications();
  const icons = apps.map(icon);
  bar.append(...icons);
  const guest = SHARED_SESSION.test(location.pathname) && location.hash.length > 1;
  apps.forEach((app, i) => (guest || keptWindows(app)) && launch(app, icons[i]));
} catch (error) {
  bar.textContent = String(error);
}
