// The desktop: an icon bar with the applications listed in apps.json,
// each served from its own directory (/drawplus/, /zap/, ...). A click
// on an icon starts the application; once it runs, a click asks it for
// another window.

const LAUNCH_EVENT = "wimp-launch";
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

const bar = document.getElementById("iconbar");
try {
  bar.append(...(await applications()).map(icon));
} catch (error) {
  bar.textContent = String(error);
}
