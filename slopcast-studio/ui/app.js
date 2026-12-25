// Slopcast Studio's window: the station library, the station page, settings, and saving.
import { readTags, decode, wav, logo, clock, songLength, LONG } from "./media.js";
import { sleeveFor, drawSleeve, accentOf, APP_ACCENT } from "./sleeve.js";

const { invoke, Channel } = window.__TAURI__.core;
const $ = (id) => document.getElementById(id);

/** The station open on its page. tracks: {src: "existing"|"new", file?, blob?, long?, title, artist, seconds, lufs?, kind?} */
let current = null;
/** Every station in the mods folder, with its cover (an image URL) and accent. */
let stations = [];
let busy = false;
let mods = null;
let view = "library";
/** The mod's status (mod_status), the game exe's last check, and whether the game runs. */
let modStatus = null;
let gameCheck = null;
let gameRunning = false;
let modBusy = false;

const ICON = {
  up: '<svg class="i" viewBox="0 0 20 20" aria-hidden="true"><path d="M10 15V5M5.5 9.5L10 5l4.5 4.5"/></svg>',
  down: '<svg class="i" viewBox="0 0 20 20" aria-hidden="true"><path d="M10 5v10M5.5 10.5L10 15l4.5-4.5"/></svg>',
  remove: '<svg class="i" viewBox="0 0 20 20" aria-hidden="true"><path d="M5.5 5.5l9 9M14.5 5.5l-9 9"/></svg>',
  plus: '<svg class="i" viewBox="0 0 20 20" aria-hidden="true"><path d="M10 4v12M4 10h12"/></svg>',
  folder: '<svg class="i" viewBox="0 0 20 20" aria-hidden="true"><path d="M2.5 6V15a1.5 1.5 0 0 0 1.5 1.5h12a1.5 1.5 0 0 0 1.5-1.5V7.5A1.5 1.5 0 0 0 16 6h-6L8.5 4H4A1.5 1.5 0 0 0 2.5 5.5z"/></svg>',
  trash: '<svg class="i" viewBox="0 0 20 20" aria-hidden="true"><path d="M4 6h12M8 6V4h4v2M5.5 6l.8 10.5h7.4L14.5 6"/></svg>',
  warn: '<svg class="i" viewBox="0 0 20 20" aria-hidden="true"><path d="M10 3l7.5 13h-15z"/><path d="M10 8v3.5M10 14v.01"/></svg>',
  check: '<svg class="i" viewBox="0 0 20 20" aria-hidden="true"><path d="M4.5 10.5l3.5 3.5 7.5-8"/></svg>',
  plug: '<svg class="i" viewBox="0 0 20 20" aria-hidden="true"><path d="M7 3v4M13 3v4M5 7h10v3a5 5 0 0 1-10 0zM10 15v2.5"/></svg>',
};

const GRIP = '<svg class="i" viewBox="0 0 20 20" aria-hidden="true"><circle cx="7.5" cy="5" r="1.4"/><circle cx="12.5" cy="5" r="1.4"/><circle cx="7.5" cy="10" r="1.4"/><circle cx="12.5" cy="10" r="1.4"/><circle cx="7.5" cy="15" r="1.4"/><circle cx="12.5" cy="15" r="1.4"/></svg>';

const songs = (n) => `${n} song${n === 1 ? "" : "s"}`;
const minutes = (sec) => {
  const m = Math.round(sec / 60);
  return m < 60 ? `${m} min` : `${Math.floor(m / 60)} h ${String(m % 60).padStart(2, "0")} min`;
};
const setAccent = (el, a) => {
  el.style.setProperty("--accent-h", a.h);
  el.style.setProperty("--accent-s", `${a.s}%`);
  el.style.setProperty("--accent-l", `${a.l ?? 60}%`);
};

// -------------------------------------------------------------- views

function show(name) {
  view = name;
  if (!$("toast-act").hidden) hideToast();
  for (const v of ["library", "station", "settings", "modpage", "report"]) $(v).hidden = v !== name;
  $("nav-library").setAttribute("aria-current", String(name === "library" && "page"));
  $("nav-settings").setAttribute("aria-current", String(name === "settings" && "page"));
  $("nav-mod").setAttribute("aria-current", String((name === "modpage" || name === "report") && "page"));
  if (name === "modpage") {
    localStorage.setItem("sawModPage", "1");
    if (!gameCheck && modStatus?.game) checkGame();
  }
  markSide();
}

/** Leaves the station page, asking first when it has unsaved changes. */
async function leave(then) {
  if (busy) return;
  if (view === "station" && current?.dirty && !(await ask("Leave this station without saving your changes?", "Discard changes"))) return;
  if (view === "station") current = null;
  await then();
}

// ------------------------------------------------------------ library

async function start() {
  await document.fonts.load("800 20px Archivo").catch(() => {});
  const boot = await invoke("bootstrap");
  showMods(boot.mods);
  setRunning(boot.gameRunning);
  setInterval(async () => setRunning(await invoke("game_running")), 5000);
  await refresh();
  await modRefresh();
  // The first time, while the mod is not in the game yet, open on its page.
  if (mods && !localStorage.getItem("sawModPage") && modStatus.state !== "installed") show("modpage");
  checkUpdate(false);
}

async function refresh() {
  const list = mods ? await invoke("list_stations") : [];
  stations = await Promise.all(list.map(async (s) => {
    const canvas = await sleeveFor({ name: s.name, logo: s.logo });
    return { ...s, cover: s.logo || canvas.toDataURL(), accent: accentOf(canvas, s.name) };
  }));
  renderLibrary();
  renderSide();
}

function renderLibrary() {
  const n = stations.length;
  $("lib-sub").hidden = !n;
  $("lib-sub").textContent = `${n} station${n === 1 ? "" : "s"} in your mods folder`;
  $("nav-count").textContent = n || "";
  $("lib-empty").hidden = !!n;
  $("empty-title").textContent = mods ? "Make your first station" : "First, find your mods folder";
  $("empty-text").textContent = mods
    ? "Pick a name, a picture and some of your own songs, or drop music files anywhere on this window. The station shows up in the game's station menu the next time the game starts."
    : "Studio saves stations into VODKA's mods folder and couldn't find it on its own. Show it where the folder is, then make your first station.";

  const grid = $("grid");
  grid.replaceChildren();
  for (const s of stations) {
    const li = document.createElement("li");
    const b = Object.assign(document.createElement("button"), { type: "button", className: "tile" });
    setAccent(b, s.accent);
    const bad = s.problems.length > 0;
    const off = !s.enabled;
    if (off) b.classList.add("off");
    b.setAttribute("aria-label", `${s.name}, ${songs(s.tracks)}${off ? ", off" : ""}${bad ? ", won't play until fixed" : ""}`);
    b.innerHTML = `<span class="cover"><img alt="" draggable="false"></span>
      <span class="tile-name"></span>
      <span class="tile-meta${bad ? " bad" : ""}">${bad ? `${ICON.warn}Won't play until fixed` : off ? `Off · ${songs(s.tracks)}` : songs(s.tracks)}</span>`;
    b.querySelector("img").src = s.cover;
    b.querySelector(".tile-name").textContent = s.name;
    b.onclick = () => openStation(s.folder);
    li.className = "station-cell";
    li.append(b, quickSwitch(s));
    grid.append(li);
  }
  const add = document.createElement("li");
  add.innerHTML = mods
    ? `<button type="button" class="tile add"><span class="cover">${ICON.plus}<span>New station</span></span>
      <span class="tile-meta">or drop music files here</span></button>`
    : `<button type="button" class="tile add first"><span class="cover">${ICON.folder}<span>Choose mods folder…</span></span>
      <span class="tile-meta">VODKA's mods folder</span></button>`;
  add.querySelector("button").onclick = () => (mods ? newStation() : chooseMods());
  grid.append(add);
  // An empty library still shows where the covers will go.
  if (!n) {
    if (mods) add.querySelector("button").classList.add("first");
    for (let k = 0; k < 2; k++) grid.append(Object.assign(document.createElement("li"), { className: "slot", ariaHidden: "true", innerHTML: '<span class="cover"></span>' }));
  }
}

/** The library's quick on/off: beside the tile, not in it, so clicking the cover still opens the station. */
function quickSwitch(s) {
  const label = Object.assign(document.createElement("label"), { className: "mini-switch", title: s.enabled ? "On in the game. Click to turn off." : "Off in the game. Click to turn on." });
  label.innerHTML = `<input type="checkbox" role="switch"><span class="knob" aria-hidden="true"></span>`;
  const input = label.querySelector("input");
  input.checked = s.enabled;
  input.setAttribute("aria-label", `${s.name} in the game`);
  input.onchange = async () => {
    input.disabled = true;
    if (!(await toggleStation(s.folder, input.checked))) input.checked = !input.checked;
    input.disabled = false;
  };
  return label;
}

function renderSide() {
  const ul = $("side-list");
  ul.replaceChildren();
  for (const s of stations) {
    const li = document.createElement("li");
    const b = Object.assign(document.createElement("button"), { type: "button", className: "side-row" });
    b.dataset.folder = s.folder;
    setAccent(b, s.accent);
    const bad = s.problems.length > 0;
    if (!s.enabled) b.classList.add("off");
    b.innerHTML = `<img alt="" draggable="false"><span class="side-text"><span class="side-name"></span><span class="side-meta${bad ? " bad" : ""}">${bad ? "Won't play" : s.enabled ? songs(s.tracks) : "Off"}</span></span>`;
    b.querySelector("img").src = s.cover;
    b.querySelector(".side-name").textContent = s.name;
    b.title = s.name;
    b.onclick = () => openStation(s.folder);
    li.append(b);
    ul.append(li);
  }
  markSide();
}

function markSide() {
  for (const b of $("side-list").querySelectorAll(".side-row")) {
    const on = view === "station" && current?.folder === b.dataset.folder;
    if (on) b.setAttribute("aria-current", "page");
    else b.removeAttribute("aria-current");
  }
}

// ------------------------------------------------------------- settings

// -------------------------------------------------------------- the mod

function setRunning(on) {
  if (on === gameRunning) return;
  gameRunning = on;
  $("game-banner").hidden = !on;
  renderMod();
}

async function modRefresh() {
  modStatus = await invoke("mod_status");
  renderMod();
  renderLog(await invoke("mod_log"));
}

/** The mod's log, with what it did the last time the game ran. */
function renderLog(log) {
  $("log-path").textContent = log ? log.path : "No log yet";
  $("log-when").textContent = log
    ? `Last written ${new Date(log.written * 1000).toLocaleString([], { dateStyle: "medium", timeStyle: "short" })}. If your stations don't show in the game, it says why.`
    : "The mod writes it when the game starts.";
  $("open-log").disabled = !log;
}

// ---------------------------------------------------------------- report

let reportCode = "";
let reportSent = false;

/** What the player wrote, with the report's code (no letters or digits that look alike). */
function reportSaid() {
  const letters = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
  reportCode ||= "SC-" + [...crypto.getRandomValues(new Uint8Array(4))].map((b) => letters[b % letters.length]).join("");
  return { code: reportCode, kind: $("report-kind").value, text: $("report-text").value, email: $("report-contact").value };
}

async function previewReport() {
  if (!$("report-preview").open) return;
  try {
    $("report-body").textContent = await invoke("make_report", { said: reportSaid() });
  } catch (e) {
    $("report-body").textContent = String(e);
  }
}

/** Empty, or an address; Studio's own side checks it again. */
const emailOk = () => /^$|^[\w.%+-]+@([a-z\d-]+\.)+[a-z]{2,}$/i.test($("report-contact").value.trim());

function showEmailErr(bad) {
  $("report-contact-err").hidden = !bad;
  if (bad) $("report-contact").setAttribute("aria-invalid", "true");
  else $("report-contact").removeAttribute("aria-invalid");
}

/** Whether the form can go; shows what to put right. */
function reportReady() {
  const missing = !$("report-kind").value;
  $("report-kind-err").hidden = !missing;
  $("report-kind").setAttribute("aria-invalid", String(missing));
  const badEmail = !emailOk();
  showEmailErr(badEmail);
  if (missing) $("report-kind").focus();
  else if (badEmail) $("report-contact").focus();
  return !missing && !badEmail;
}

/** Sends the report, or saves it in Downloads. A sent one can't be sent again. */
async function finishReport(command, doing, done) {
  if (!reportReady()) return;
  $("report-send").disabled = $("report-save").disabled = true;
  $("report-done").className = "hint";
  $("report-done").textContent = doing;
  let sent = false;
  try {
    const result = await invoke(command, { said: reportSaid() });
    $("report-done").textContent = done(result);
    sent = command === "send_report";
  } catch (err) {
    $("report-done").className = "err";
    $("report-done").textContent = String(err);
  } finally {
    $("report-save").disabled = false;
    $("report-send").disabled = sent;
    reportSent = sent || reportSent;
  }
}

const sendReport = () => finishReport("send_report", "Sending…", () => `Sent, thank you. Its code is ${reportCode}: give it if you ask about this problem.`);
const saveReport = () => finishReport("save_report", "Saving…", (path) => `Saved as ${path}. Its code is ${reportCode}.`);

/** The report page. After one was sent it starts a new one, with a code of its own. */
function openReport() {
  $("report-done").textContent = "";
  if (reportSent) {
    $("report-form").reset();
    reportCode = "";
    reportSent = $("report-send").disabled = false;
    $("report-preview").open = false;
  }
  show("report");
  $("report-kind").focus();
}

const open = (command) => invoke(command).catch((e) => toast(String(e), true));

/** What each state says, on the page, in the sidebar and above the library. */
function modWords(st) {
  const v = modStatus.version;
  switch (st.state) {
    case "noMods":
      return { title: "Choose your mods folder first", text: "Studio installs the mod in the mods folder your stations go to.", nav: "", prompt: null };
    case "installed":
      return { title: "Installed", text: `Slopcast ${v} is in your mods folder. The game loads it when it starts.`, nav: "ok", prompt: null };
    case "outdated":
      return { title: "An update is ready", text: `The mod in your mods folder isn't the one that comes with this Studio (${v}). Update it to get the latest fixes.`, nav: "Update", act: "Update", prompt: "A newer <strong>Slopcast</strong> comes with this Studio." };
    case "other":
      return { title: "A copy Studio didn't install", text: `${st.files.join(" and ")} is already in the mods folder, put there by hand. Installing sets it aside (renamed, so the game skips it) and puts Slopcast ${v} in its place.`, nav: "Check", act: "Install", prompt: "Your mods folder has a copy of <strong>Slopcast</strong> that Studio didn't install." };
    default:
      return { title: "Not installed", text: "The game won't play your stations until the mod is installed.", nav: "Not installed", act: "Install", prompt: "<strong>Slopcast isn't installed</strong>, so the game won't play these stations yet." };
  }
}

function renderMod() {
  if (!modStatus) return;
  const st = modStatus;
  const w = modWords(st);
  const ok = st.state === "installed";

  // Sidebar and library.
  const nav = $("nav-mod-state");
  nav.className = "nav-state" + (w.nav === "ok" ? " ok" : w.nav === "Update" ? " note" : w.nav ? " bad" : "");
  nav.textContent = w.nav === "ok" ? "" : w.nav;
  $("nav-mod").title = w.title;
  $("lib-mod").hidden = !w.prompt || !mods;
  if (w.prompt) $("lib-mod-text").innerHTML = w.prompt;
  $("lib-mod-go").textContent = `${w.act || "Install"} the mod…`;

  // The page.
  const badge = $("mod-badge");
  badge.className = "mod-badge" + (ok ? " ok" : st.state === "notInstalled" || st.state === "other" ? " bad" : "");
  badge.innerHTML = ok ? ICON.check : st.state === "outdated" ? ICON.up : ICON.plug;
  $("mod-title").textContent = st.packaged ? w.title : "This build of Studio carries no mod";
  $("mod-text").textContent = st.packaged ? w.text : "Build the mod first (cargo build --release at the top of the repository), then build Studio again.";
  if (st.packaged && gameRunning && w.act) $("mod-text").textContent += " Close the game first.";

  const install = $("mod-install");
  install.hidden = !w.act && st.state !== "noMods";
  install.textContent = st.state === "noMods" ? "Choose folder…" : modBusy ? "Working…" : w.act || "Install";
  const passes = gameCheck?.supported && gameCheck.exe === st.game?.path;
  install.disabled = st.state !== "noMods" && (!st.packaged || modBusy || gameRunning || !passes);
  install.title = install.disabled && !passes && st.packaged ? "Studio checks your game exe first" : "";
  const remove = $("mod-remove");
  remove.hidden = !(ok || st.state === "outdated");
  remove.disabled = modBusy || gameRunning;

  // The game exe.
  const from = { chosen: "Chosen here", launcher: "Found from the VODKA launcher's game folder" };
  $("game-path").textContent = st.game ? st.game.path : "Not found";
  $("game-source").textContent = st.game ? from[st.game.source] || "" : "Studio couldn't find it from the VODKA launcher. Choose the game's exe.";
  $("change-game").textContent = st.game ? "Change…" : "Choose exe…";
  $("change-game").className = st.game ? "btn ghost" : "btn primary";
}

function showCheck(text, kind) {
  const c = $("game-check");
  c.className = "check" + (kind ? ` ${kind}` : "");
  c.innerHTML = kind === "ok" ? ICON.check : kind === "bad" ? ICON.warn : "";
  c.append(text);
}

/** Checks the game exe (a newly chosen one when `path` is given). */
async function checkGame(path) {
  showCheck("Checking the game exe…");
  $("change-game").disabled = true;
  try {
    gameCheck = await invoke("check_game", path ? { path } : {});
    const build = gameCheck.testedBuild ? "the build Slopcast was tested on" : "found by signature in a build Slopcast wasn't tested on";
    if (gameCheck.supported) showCheck(`The mod can run on this exe: ${gameCheck.found} of ${gameCheck.total} addresses found, ${build}.`, "ok");
    else showCheck(`${gameCheck.verdict} Missing: ${gameCheck.missing.join("; ")}`, "bad");
  } catch (e) {
    gameCheck = null;
    showCheck(String(e), "bad");
  } finally {
    $("change-game").disabled = false;
    await modRefresh();
  }
}

async function chooseGame() {
  const dialog = window.__TAURI__.dialog;
  const exe = dialog ? await dialog.open({ title: "Choose the game's exe", filters: [{ name: "Game exe", extensions: ["exe"] }] }) : null;
  if (exe) await checkGame(exe);
}

async function installMod() {
  if (modStatus?.state === "noMods") return chooseMods();
  if (modBusy) return;
  modBusy = true;
  renderMod();
  try {
    const done = await invoke("install_mod");
    const aside = done.some((l) => l.startsWith("Set aside"));
    const moved = done.some((l) => l.startsWith("Moved your stations"));
    const what = done.some((l) => l.startsWith("Updated")) ? "updated" : "installed";
    toast(`Slopcast is ${what}${aside ? ", the old copy set aside" : ""}${moved ? ", and your stations moved into its folder" : ""}. Start the game to hear your stations.`);
    await refresh();
  } catch (e) {
    toast(String(e), true);
  } finally {
    modBusy = false;
    await modRefresh();
  }
}

async function removeMod() {
  if (modBusy) return;
  if (!(await ask("Remove Slopcast from the mods folder? Your stations stay, and the game just won't play them until you install it again.", "Remove"))) return;
  modBusy = true;
  renderMod();
  try {
    await invoke("remove_mod");
    toast("Slopcast is removed. Your stations are still in the mods folder.");
  } catch (e) {
    toast(String(e), true);
  } finally {
    modBusy = false;
    await modRefresh();
  }
}

function showMods(m) {
  mods = m;
  const from = { chosen: "Chosen here", launcher: "Found from the VODKA launcher", default: "VODKA's usual place" };
  $("mods-path").textContent = m ? m.dir : "Not set";
  $("mods-source").textContent = m ? from[m.source] || m.source : "Studio needs it to find and save stations.";
  $("change-mods").textContent = m ? "Change folder…" : "Choose folder…";
  $("change-mods").className = m ? "btn ghost" : "btn primary";
}

async function chooseMods() {
  const dialog = window.__TAURI__.dialog;
  const dir = dialog ? await dialog.open({ directory: true, title: "Choose VODKA's mods folder" }) : null;
  if (!dir) return;
  try {
    showMods(await invoke("choose_mods_dir", { path: dir }));
    await refresh();
    await modRefresh();
    toast("Mods folder changed.");
  } catch (e) {
    toast(String(e), true);
  }
}

// ---------------------------------------------------------- station page

function newStation(tracks = []) {
  return leave(() => {
    if (!mods) return show("settings");
    current = { folder: null, base: {}, name: "", order: "in_order", logo: null, logoUrl: null, oldLogo: null, tracks, dirty: tracks.length > 0 };
    showStation([]);
    $("name").focus();
  });
}

function openStation(folder) {
  if (view === "station" && current?.folder === folder) return;
  return leave(() => loadStation(folder));
}

async function loadStation(folder) {
  try {
    const l = await invoke("load_station", { folder });
    const s = l.station;
    current = {
      folder, base: s, name: s.name || "", order: s.order || "in_order",
      logo: null, logoUrl: l.logo, oldLogo: s.logo || null,
      tracks: (s.tracks || []).map((t) => ({ src: "existing", file: t.file, title: t.title || "", artist: t.artist || "", seconds: t.seconds || 0, lufs: t.lufs, kind: t.kind })),
      dirty: false,
    };
    // A problem that names a song is also shown on that song's row.
    const problems = l.problems.map((p) => {
      const m = /^track (\d+): (.*)$/s.exec(p);
      if (!m) return p;
      const t = current.tracks[m[1] - 1];
      if (t) t.problem = m[2];
      return `Song ${m[1]}: ${m[2]}`;
    });
    showStation(problems);
  } catch (e) {
    toast(String(e), true);
  }
}

function showStation(problems) {
  const isNew = !current.folder;
  $("name").value = current.name;
  $("name").removeAttribute("aria-invalid");
  $("name-err").hidden = $("songs-err").hidden = true;
  document.querySelector(`input[name="order"][value="${current.order === "shuffle" ? "shuffle" : "in_order"}"]`).checked = true;
  $("delete").closest(".danger-zone").hidden = isNew;
  $("enabled-wrap").hidden = isNew;
  showEnabled();
  const p = $("problems");
  p.hidden = !problems.length;
  p.replaceChildren();
  if (problems.length) {
    p.innerHTML = ICON.warn;
    const text = document.createElement("p");
    text.append(Object.assign(document.createElement("strong"), { textContent: "The game leaves this station out until it's fixed. " }), problems.join("; ") + ".");
    p.append(text);
  }
  nameCount();
  paintCover();
  renderSongs();
  dirtyState();
  show("station");
  $("station").querySelector(".scroller").scrollTop = 0;
}

/** The on/off switch shows the saved station's state; it is not part of the unsaved changes. */
function showEnabled() {
  const on = current.base.enabled !== false;
  $("enabled").checked = on;
  $("enabled-text").textContent = on ? "On in the game" : "Off in the game";
  $("off-note").hidden = on || !current.folder;
}

/** Turns a saved station on or off and refreshes the lists; false when it could not. */
async function toggleStation(folder, on) {
  if (busy) return false;
  try {
    await invoke("set_station_enabled", { folder, enabled: on });
  } catch (e) {
    toast(String(e), true);
    return false;
  }
  if (current?.folder === folder) {
    if (on) delete current.base.enabled;
    else current.base.enabled = false;
  }
  await refresh();
  toast(on ? "Turned on. The game plays it the next time it starts." : "Turned off. The game leaves it out the next time it starts. Nothing was deleted.");
  return true;
}

async function setEnabled(on) {
  if (current?.folder) await toggleStation(current.folder, on);
  if (current) showEnabled();
}

function changed() {
  current.dirty = true;
  dirtyState();
}

function dirtyState() {
  const isNew = !current.folder;
  setStatus(current.dirty ? "Unsaved changes" : isNew ? "Not saved yet" : "All changes saved");
  $("station").classList.toggle("dirty", current.dirty);
  $("cancel").textContent = isNew ? "Cancel" : "Discard changes";
  $("cancel").disabled = $("save").disabled = !isNew && !current.dirty;
}

function nameCount() {
  const n = $("name").value.length;
  $("name-count").textContent = `${n} / 40`;
  $("name-count").classList.toggle("full", n >= 40);
}

async function paintCover() {
  if (!current) return;
  const c = $("sleeve");
  await drawSleeve(c, { name: $("name").value, logo: current.logoUrl });
  const accent = current.logoUrl || $("name").value.trim() ? accentOf(c, $("name").value) : APP_ACCENT;
  setAccent($("station"), accent);
  // The wash keeps the cover's light and shape but takes the accent's hue, so it never paints a state colour.
  const wash = $("hero-wash");
  const w = wash.getContext("2d");
  w.globalCompositeOperation = "source-over";
  w.drawImage(c, 0, 0, wash.width, wash.height);
  w.globalCompositeOperation = "color";
  w.fillStyle = `hsl(${accent.h} ${accent.s}% 50%)`;
  w.fillRect(0, 0, wash.width, wash.height);
  w.globalCompositeOperation = "source-over";
  $("logo-remove").hidden = !current.logoUrl;
  $("cover-hint-text").textContent = current.logoUrl ? "Change picture" : "Choose picture";
  $("logo-choose").title = current.logoUrl ? "Change picture" : "Choose picture";
  $("logo-choose-text").textContent = current.logoUrl ? "Change picture…" : "Choose picture…";
}

function heroMeta() {
  const n = current.tracks.length;
  const total = current.tracks.reduce((s, t) => s + (t.seconds || 0), 0);
  $("hero-meta").textContent = n ? `${songs(n)} · ${minutes(total)}` : "No songs yet";
}

/** Moves a song to another place in the list; `focus` picks what to focus in its row. */
function moveSong(from, to, focus) {
  if (busy || from === to || to < 0 || to >= current.tracks.length) return;
  current.tracks.splice(to, 0, ...current.tracks.splice(from, 1));
  changed();
  renderSongs();
  const row = $("songs").children[to];
  if (focus) (row.querySelector(`${focus}:not(:disabled)`) || row.querySelector("button:not(:disabled)")).focus();
}

function removeSong(i) {
  const station = current;
  const [t] = station.tracks.splice(i, 1);
  changed();
  renderSongs();
  const list = $("songs");
  (list.children[Math.min(i, list.children.length - 1)]?.querySelector(".rm") || $("add-songs")).focus();
  toast(`Removed ${t.title.trim() || "the song"}.`, false, () => {
    if (current !== station || busy) return;
    station.tracks.splice(Math.min(i, station.tracks.length), 0, t);
    changed();
    renderSongs();
    list.children[i]?.querySelector(".rm").focus();
  });
}

/** The song being dragged by its number, or -1. */
let dragSong = -1;

/** Where a dragged song would land: the row under the pointer, and which side of it. */
function dropSpot(e) {
  const row = e.target.closest?.(".song");
  if (!row) return null;
  const box = row.getBoundingClientRect();
  return { row, after: e.clientY > box.top + box.height / 2 };
}

function clearDropMarks() {
  for (const r of $("songs").children) r.classList.remove("drop-before", "drop-after");
}

$("songs").addEventListener("dragover", (e) => {
  if (dragSong < 0) return;
  clearDropMarks();
  const spot = dropSpot(e);
  if (spot) spot.row.classList.add(spot.after ? "drop-after" : "drop-before");
});
$("songs").addEventListener("drop", (e) => {
  const spot = dropSpot(e);
  if (dragSong < 0 || !spot) return;
  const from = dragSong;
  const at = [...$("songs").children].indexOf(spot.row) + (spot.after ? 1 : 0);
  dragSong = -1;
  clearDropMarks();
  moveSong(from, at > from ? at - 1 : at);
});

function renderSongs() {
  const list = $("songs");
  list.replaceChildren();
  current.tracks.forEach((t, i) => {
    const li = document.createElement("li");
    li.className = "song" + (t.src === "new" ? " new" : "") + (t.problem ? " bad" : "");
    li.innerHTML = `<span class="n" draggable="true" title="Drag to move"><span class="num">${i + 1}</span>${GRIP}</span>
      <input class="t" aria-label="Title of song ${i + 1}" placeholder="Title">
      <input class="a" aria-label="Artist of song ${i + 1}" placeholder="Artist">
      <span class="len">${clock(t.seconds)}</span>
      <div class="tools">
        <button class="btn icon up" type="button" aria-label="Move song ${i + 1} up" title="Move up (Alt+Up)">${ICON.up}</button>
        <button class="btn icon down" type="button" aria-label="Move song ${i + 1} down" title="Move down (Alt+Down)">${ICON.down}</button>
        <button class="btn icon rm" type="button" aria-label="Remove song ${i + 1}" title="Remove">${ICON.remove}</button>
      </div>`;
    const title = li.querySelector(".t"), artist = li.querySelector(".a");
    title.value = t.title;
    artist.value = t.artist;
    title.oninput = () => ((t.title = title.value), changed());
    artist.oninput = () => ((t.artist = artist.value), changed());
    if (t.problem) li.append(Object.assign(document.createElement("p"), { className: "song-err", textContent: `${/^\S*[\\/]/.test(t.problem) ? t.problem[0] : t.problem[0].toUpperCase()}${t.problem.slice(1)}.` }));
    li.onkeydown = (e) => {
      if (!e.altKey || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return;
      e.preventDefault();
      const at = [".t", ".a", ".up", ".down", ".rm"].find((c) => e.target.matches(c));
      moveSong(i, i + (e.key === "ArrowUp" ? -1 : 1), at);
    };
    const grip = li.querySelector(".n");
    grip.ondragstart = (e) => {
      dragSong = i;
      e.dataTransfer.effectAllowed = "move";
      e.dataTransfer.setData("application/x-slopcast-song", String(i));
      e.dataTransfer.setDragImage(li, 20, 20);
      li.classList.add("dragging");
    };
    grip.ondragend = () => {
      dragSong = -1;
      li.classList.remove("dragging");
      clearDropMarks();
    };
    li.querySelector(".up").disabled = i === 0;
    li.querySelector(".down").disabled = i === current.tracks.length - 1;
    li.querySelector(".up").onclick = () => moveSong(i, i - 1, ".up");
    li.querySelector(".down").onclick = () => moveSong(i, i + 1, ".down");
    li.querySelector(".rm").onclick = () => removeSong(i);
    list.append(li);
  });
  const n = current.tracks.length;
  $("table-head").hidden = !n;
  const drop = $("drop");
  drop.classList.toggle("compact", n > 0);
  drop.querySelector("strong").textContent = n ? "Drop more music files anywhere on this window" : "Drop music files here";
  if (n) $("songs-err").hidden = true;
  heroMeta();
}

async function addSongs(files) {
  if (!current || busy) return;
  busy = true;
  const list = [...files];
  let added = 0;
  const failed = [];
  for (const [i, file] of list.entries()) {
    setStatus(`Reading ${i + 1} of ${list.length}: ${file.name}`);
    try {
      const length = await songLength(file);
      const long = length !== null && length > LONG;
      // The tags are at the start: a long song is not read whole for them.
      const bytes = await (long ? file.slice(0, 16 << 20) : file).arrayBuffer();
      const tags = readTags(bytes, file.name);
      const seconds = long ? (Number.isFinite(length) ? length : 0) : (await decode(bytes)).duration;
      current.tracks.push({ src: "new", blob: file, long, title: tags.title, artist: tags.artist, seconds });
      added++;
    } catch {
      failed.push(file.name);
    }
  }
  busy = false;
  if (added) changed();
  renderSongs();
  if (failed.length) setStatus(`Not added, not audio Studio can read: ${failed.join(", ")}`, true);
  else setStatus(`${songs(added)} added. Save to keep them.`);
}

async function chooseLogo(file) {
  try {
    const l = await logo(file);
    current.logo = l.bytes;
    current.logoUrl = l.url;
    changed();
    paintCover();
  } catch {
    setStatus(`${file.name} is not a picture Studio can read.`, true);
  }
}

function removeLogo() {
  current.logo = null;
  current.logoUrl = null;
  current.oldLogo = null;
  changed();
  paintCover();
}

async function discard() {
  if (busy || !current) return;
  if (!current.folder) return leave(() => show("library"));
  if (!(await ask("Discard your changes to this station?", "Discard changes"))) return;
  await loadStation(current.folder);
}

// ----------------------------------------------------------------- save

async function save() {
  if (!current || busy || (current.folder && !current.dirty)) return;
  const name = $("name").value.trim();
  let bad = false;
  if (!name) {
    $("name").setAttribute("aria-invalid", "true");
    $("name-err").hidden = false;
    bad = true;
  }
  if (!current.tracks.length) {
    $("songs-err").hidden = false;
    bad = true;
  }
  if (bad) {
    setStatus("Fix the marked fields to save.", true);
    (name ? $("add-songs") : $("name")).focus();
    return;
  }
  busy = true;
  $("save").disabled = $("cancel").disabled = true;
  $("station").setAttribute("aria-busy", "true");
  // What is typed while it saves would be lost when the saved station loads again.
  const page = $("station").querySelector(".scroller");
  page.inert = true;
  let failed = null;
  let token = null;
  try {
    token = await invoke("begin_save", { name, folder: current.folder });
    let logoFile = null;
    if (current.logo) {
      await send(token, "logo.png", current.logo);
      logoFile = "logo.png";
    } else if (current.oldLogo && current.folder) {
      await invoke("keep_file", { token, from: current.oldLogo, to: "logo.png" });
      logoFile = "logo.png";
    }
    const tracks = [];
    for (const [i, t] of current.tracks.entries()) {
      const file = `tracks/${String(i + 1).padStart(3, "0")}.wav`;
      setStatus(`Saving song ${i + 1} of ${current.tracks.length}…`);
      $("save").textContent = `Saving ${i + 1}/${current.tracks.length}`;
      if (t.src === "existing") await invoke("keep_file", { token, from: t.file, to: file });
      else if (t.long) await sendLong(token, file, t, `song ${i + 1} of ${current.tracks.length}`);
      else await send(token, file, wav(await decode(await t.blob.arrayBuffer())));
      const entry = { file, title: t.title.trim(), artist: t.artist.trim(), seconds: Math.round(t.seconds * 100) / 100 };
      // A kept song's loudness stays; new songs are measured when it saves.
      if (t.src === "existing" && typeof t.lufs === "number") entry.lufs = t.lufs;
      if (t.kind && t.kind !== "song") entry.kind = t.kind;
      tracks.push(entry);
    }
    // What the editor does not show (volume, the game object) is kept.
    const order = document.querySelector('input[name="order"]:checked').value;
    const station = { ...current.base, format: 1, name, order, tracks };
    if (logoFile) station.logo = logoFile;
    else delete station.logo;
    if (tracks.some((t) => t.lufs === undefined)) setStatus("Measuring the songs' loudness…");
    const folder = await invoke("commit_save", { token, station: JSON.stringify(station) });
    token = null;
    current.dirty = false;
    await refresh();
    await loadStation(folder);
    toast("Saved. The game picks it up the next time it starts.");
  } catch (e) {
    failed = String(e);
    if (token !== null) await invoke("cancel_save", { token }).catch(() => {});
  } finally {
    busy = false;
    page.inert = false;
    $("save").textContent = "Save station";
    $("station").removeAttribute("aria-busy");
    if (current) dirtyState();
    if (failed !== null) setStatus(`Not saved: ${failed}`, true);
  }
}

/** Bytes per write_file: each piece is copied several times on its way to the app. */
const PIECE = 4 << 20;

/** Sends a file of the save (a Uint8Array or a Blob) a piece at a time. */
async function send(token, path, data, progress = () => {}) {
  const size = data.size ?? data.length;
  for (let at = 0; at === 0 || at < size; at += PIECE) {
    progress(Math.floor((at / size) * 100));
    const piece = data.slice(at, at + PIECE);
    const bytes = piece instanceof Blob ? new Uint8Array(await piece.arrayBuffer()) : piece;
    await invoke("write_file", bytes, { headers: { "x-token": String(token), "x-path": path, "x-at": String(at) } });
  }
}

/** Over this many seconds a song the app cannot convert (Ogg and Opus, where Windows has no decoder for them) is refused:
 *  decoding it here could take all the PC's memory. */
const TOO_LONG = 1800;

/** Sends a long song as it is, for the app to convert. */
async function sendLong(token, to, t, which) {
  const ext = /\.(mp3|m4a|mp4|aac|ogg|opus|flac|wav|webm)$/i.exec(t.blob.name)?.[1].toLowerCase() ?? "mp3";
  const from = `source.${ext}`;
  await send(token, from, t.blob, (done) => setStatus(`Saving ${which}: ${done}%`));
  setStatus(`Converting ${which}. A long one takes a moment…`);
  try {
    t.seconds = await invoke("convert_song", { token, from, to });
  } catch (e) {
    if (!t.seconds || t.seconds > TOO_LONG) {
      const hint = /cannot convert/.test(e) ? ". Turn it into an MP3 and add that instead." : ".";
      throw `${t.blob.name}: ${e}${hint}`;
    }
    await send(token, to, wav(await decode(await t.blob.arrayBuffer())));
  }
}

async function remove() {
  if (!current?.folder || busy) return;
  if (!(await ask(`Delete "${current.name}" and its songs from the mods folder? Your original music files are not touched.`, "Delete station"))) return;
  try {
    await invoke("delete_station", { folder: current.folder });
    current = null;
    await refresh();
    show("library");
    toast("Station deleted.");
  } catch (e) {
    setStatus(String(e), true);
  }
}

// ------------------------------------------------------------ updates

/** The last check_update answer, and whether an update is downloading. */
let update = null;
let updating = false;

/** Looks for a newer Studio. `asked`: from Settings' button, so say what came of it. */
async function checkUpdate(asked) {
  const btn = $("check-update");
  btn.disabled = true;
  if (asked) $("studio-update").textContent = "Looking…";
  try {
    update = await invoke("check_update");
  } catch (e) {
    $("studio-version").textContent = `Version ${modStatus?.version ?? ""}`;
    if (asked) $("studio-update").textContent = String(e);
    btn.disabled = false;
    return;
  }
  btn.disabled = !update.enabled;
  renderUpdate(asked);
}

function renderUpdate(asked = false) {
  if (!update) return;
  $("studio-version").textContent = `Version ${update.current}`;
  const note = $("studio-update");
  if (!update.enabled) note.textContent = "This build doesn't look for updates.";
  else if (update.version) note.textContent = `Version ${update.version} is ready to install.`;
  else note.textContent = asked ? "You have the latest version." : "";
  const later = sessionStorage.getItem("updateLater") === update.version;
  $("update-banner").hidden = !update.version || (later && !asked);
  if (update.version) $("update-text").textContent = `Slopcast Studio ${update.version} is out. You have ${update.current}.`;
  if (asked && update.version) sessionStorage.removeItem("updateLater");
}

async function installUpdate() {
  if (updating || !update?.version) return;
  if (busy) return toast("Wait for the station to finish saving, then update.", true);
  if (view === "station" && current?.dirty && !(await ask("Update now and lose your unsaved changes to this station?", "Update"))) return;
  updating = true;
  const go = $("update-go");
  go.disabled = $("update-later").disabled = true;
  go.textContent = "Downloading…";
  const progress = new Channel();
  progress.onmessage = (pct) => (go.textContent = pct >= 100 ? "Installing…" : `Downloading… ${pct}%`);
  try {
    // Studio closes here while the setup runs, and the setup opens it again.
    await invoke("install_update", { progress });
  } catch (e) {
    toast(String(e), true);
    go.textContent = "Update and restart";
    go.disabled = $("update-later").disabled = false;
    updating = false;
  }
}

// --------------------------------------------------------------- helpers

function setStatus(text, bad = false) {
  const s = $("status");
  s.textContent = text;
  s.title = text;
  s.classList.toggle("bad", bad);
}

let toastTimer = 0;
function hideToast() {
  clearTimeout(toastTimer);
  $("toast").hidden = $("toast-act").hidden = true;
}

/** A short message; with `undo`, it stays longer and offers to take the action back. */
function toast(text, bad = false, undo = null) {
  const t = $("toast");
  $("toast-text").textContent = text;
  $("toast-act").hidden = !undo;
  $("toast-act").onclick = () => (hideToast(), undo?.());
  t.classList.toggle("bad", bad);
  t.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(hideToast, bad || undo ? 7000 : 4000);
}

function ask(text, yes) {
  return new Promise((done) => {
    const back = document.activeElement;
    $("modal-text").textContent = text;
    $("modal-yes").textContent = yes;
    $("modal").hidden = false;
    $("modal-no").focus();
    const end = (v) => {
      $("modal").hidden = true;
      document.removeEventListener("keydown", keys, true);
      back?.focus?.();
      done(v);
    };
    const keys = (e) => {
      if (e.key === "Escape") { e.stopPropagation(); end(false); }
      if (e.key === "Tab") { e.preventDefault(); (document.activeElement === $("modal-no") ? $("modal-yes") : $("modal-no")).focus(); }
    };
    document.addEventListener("keydown", keys, true);
    $("modal-yes").onclick = () => end(true);
    $("modal-no").onclick = () => end(false);
  });
}

// ---------------------------------------------------------------- wiring

$("new").onclick = () => newStation();
$("nav-library").onclick = $("back").onclick = () => leave(() => show("library"));
$("nav-settings").onclick = () => leave(() => show("settings"));
$("change-mods").onclick = chooseMods;
$("nav-mod").onclick = $("lib-mod-go").onclick = () => leave(() => (show("modpage"), modRefresh()));
$("open-log").onclick = () => open("open_log");
$("report-open").onclick = openReport;
$("report-back").onclick = () => show("modpage");
$("report-form").onsubmit = (e) => (e.preventDefault(), sendReport());
$("report-save").onclick = saveReport;
$("report-contact").onblur = () => showEmailErr(!emailOk());
$("report-contact").oninput = () => emailOk() && showEmailErr(false);
$("report-kind").onchange = () => {
  $("report-kind-err").hidden = true;
  $("report-kind").removeAttribute("aria-invalid");
};
$("report-form").onchange = $("report-preview").ontoggle = previewReport;
$("by").onclick = () => open("open_repo");
$("mod-install").onclick = installMod;
$("mod-remove").onclick = removeMod;
$("change-game").onclick = chooseGame;
$("check-update").onclick = () => checkUpdate(true);
$("update-go").onclick = installUpdate;
$("update-later").onclick = () => {
  sessionStorage.setItem("updateLater", update.version);
  $("update-banner").hidden = true;
};

$("cancel").onclick = discard;
$("name").oninput = () => {
  changed();
  nameCount();
  if ($("name").value.trim()) { $("name").removeAttribute("aria-invalid"); $("name-err").hidden = true; }
  if (!current.logoUrl) paintCover();
};
for (const r of document.querySelectorAll('input[name="order"]')) r.onchange = () => changed();
$("logo-file").onchange = (e) => (e.target.files[0] && chooseLogo(e.target.files[0]), (e.target.value = ""));
$("logo-remove").onclick = removeLogo;
$("logo-choose").onclick = () => $("logo-file").click();
$("add-songs").onchange = (e) => (addSongs(e.target.files), (e.target.value = ""));
$("save").onclick = save;
$("delete").onclick = remove;
$("enabled").onchange = (e) => setEnabled(e.target.checked);

document.addEventListener("keydown", (e) => {
  if (!$("modal").hidden) return;
  // In a text field, Escape leaves the field; pressed again it leaves the page.
  if (e.key === "Escape" && e.target.matches?.(".name, .song input")) return e.target.blur();
  if (e.key === "Escape" && view === "station") return leave(() => show("library"));
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s" && view === "station") {
    e.preventDefault();
    save();
  }
});

// Files dropped on a station go into it; audio dropped anywhere else starts a new one.
let dragDepth = 0;
document.addEventListener("dragenter", (e) => {
  if (![...(e.dataTransfer?.types || [])].includes("Files")) return;
  dragDepth++;
  $("dropzone-text").textContent = view === "station" ? "Drop to add to this station" : "Drop to start a new station";
  $("dropzone").hidden = false;
});
document.addEventListener("dragover", (e) => e.preventDefault());
document.addEventListener("dragleave", () => {
  if (--dragDepth <= 0) { dragDepth = 0; $("dropzone").hidden = true; }
});
document.addEventListener("drop", async (e) => {
  e.preventDefault();
  dragDepth = 0;
  $("dropzone").hidden = true;
  const files = [...e.dataTransfer.files];
  const image = files.find((f) => f.type.startsWith("image/"));
  const audio = files.filter((f) => !f.type.startsWith("image/"));
  if (view !== "station") {
    if (!audio.length || busy || !mods) return;
    await newStation();
    if (view !== "station") return;
  }
  if (image) chooseLogo(image);
  if (audio.length) addSongs(audio);
});
window.addEventListener("beforeunload", (e) => current?.dirty && e.preventDefault());

start().catch((e) => toast(String(e), true));
