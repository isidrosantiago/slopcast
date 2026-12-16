// Slopcast Studio's window: the station list, the editor, and saving.
import { readTags, decode, loudnessGain, wav, logo, clock } from "./media.js";

const { invoke } = window.__TAURI__.core;
const $ = (id) => document.getElementById(id);

/** The station being edited. tracks: {src: "existing"|"new", file?, blob?, title, artist, seconds, gain_db, kind?} */
let current = null;
let stations = [];
let busy = false;

// ------------------------------------------------------------ start-up

async function start() {
  const boot = await invoke("bootstrap");
  showMods(boot.mods);
  $("game-banner").hidden = !boot.gameRunning;
  setInterval(async () => ($("game-banner").hidden = !(await invoke("game_running"))), 5000);
  if (boot.mods) await refresh();
  else await chooseMods("No mods folder was found. Choose VODKA's mods folder.");
}

function showMods(mods) {
  const from = { chosen: "chosen here", launcher: "from the VODKA launcher", default: "VODKA's usual place" };
  $("mods-path").textContent = mods ? `${mods.dir}\\radio (${from[mods.source] || mods.source})` : "not set";
}

async function chooseMods(note) {
  const dialog = window.__TAURI__.dialog;
  if (note) setStatus(note);
  const dir = dialog ? await dialog.open({ directory: true, title: "Choose VODKA's mods folder" }) : null;
  if (!dir) return;
  try {
    showMods(await invoke("choose_mods_dir", { path: dir }));
    await refresh();
  } catch (e) {
    setStatus(String(e), true);
  }
}

// --------------------------------------------------------- station list

async function refresh(select) {
  stations = await invoke("list_stations");
  const ul = $("stations");
  ul.replaceChildren();
  for (const s of stations) {
    const li = document.createElement("li");
    li.dataset.folder = s.folder;
    const img = s.logo ? Object.assign(document.createElement("img"), { src: s.logo }) : Object.assign(document.createElement("div"), { className: "noimg" });
    const text = document.createElement("div");
    text.innerHTML = `<div class="name"></div><div class="sub"></div>`;
    text.querySelector(".name").textContent = s.name;
    text.querySelector(".sub").textContent = `${s.tracks} song${s.tracks === 1 ? "" : "s"}`;
    if (s.problems.length) {
      const bad = Object.assign(document.createElement("div"), { className: "bad", textContent: "Won't play: needs fixing" });
      text.append(bad);
    }
    li.append(img, text);
    li.onclick = () => guard(() => open(s.folder));
    ul.append(li);
  }
  markSelected(select ?? current?.folder);
  $("empty").hidden = !!current;
}

function markSelected(folder) {
  for (const li of $("stations").children) li.classList.toggle("on", li.dataset.folder === folder);
}

/** Asks before leaving unsaved changes. */
async function guard(then) {
  if (busy) return;
  if (current?.dirty && !(await ask("Leave this station without saving your changes?", "Leave"))) return;
  await then();
}

// --------------------------------------------------------------- editor

function newStation() {
  current = { folder: null, base: {}, name: "", order: "in_order", logo: null, logoUrl: null, tracks: [], dirty: false };
  showEditor([]);
  $("name").focus();
}

async function open(folder) {
  try {
    const l = await invoke("load_station", { folder });
    const s = l.station;
    current = {
      folder, base: s, name: s.name || "", order: s.order || "in_order",
      logo: null, logoUrl: l.logo, oldLogo: s.logo || null,
      tracks: (s.tracks || []).map((t) => ({ src: "existing", file: t.file, title: t.title || "", artist: t.artist || "", seconds: t.seconds || 0, gain_db: t.gain_db || 0, kind: t.kind })),
      dirty: false,
    };
    showEditor(l.problems);
  } catch (e) {
    setStatus(String(e), true);
  }
}

function showEditor(problems) {
  $("empty").hidden = true;
  $("editor").hidden = false;
  $("name").value = current.name;
  $("shuffle").checked = current.order === "shuffle";
  $("logo-img").removeAttribute("src");
  if (current.logoUrl) $("logo-img").src = current.logoUrl;
  $("logo-hint").hidden = !!current.logoUrl;
  $("delete").hidden = !current.folder;
  const p = $("problems");
  p.hidden = !problems.length;
  p.textContent = problems.length ? "The game leaves this station out until it's fixed: " + problems.join("; ") : "";
  renderSongs();
  setStatus("");
  markSelected(current.folder);
}

function changed() {
  current.dirty = true;
  setStatus("Unsaved changes");
}

function renderSongs() {
  const body = $("songs").querySelector("tbody");
  body.replaceChildren();
  current.tracks.forEach((t, i) => {
    const tr = document.createElement("tr");
    if (t.src === "new") tr.className = "new";
    tr.innerHTML = `<td class="n">${i + 1}</td><td><input class="t"></td><td><input class="a"></td><td class="len">${clock(t.seconds)}</td>
      <td class="tools"><button class="up" title="Move up">↑</button> <button class="down" title="Move down">↓</button> <button class="rm" title="Remove">✕</button></td>`;
    const title = tr.querySelector(".t"), artist = tr.querySelector(".a");
    title.value = t.title;
    artist.value = t.artist;
    title.oninput = () => ((t.title = title.value), changed());
    artist.oninput = () => ((t.artist = artist.value), changed());
    const move = (d) => {
      const j = i + d;
      if (j < 0 || j >= current.tracks.length) return;
      [current.tracks[i], current.tracks[j]] = [current.tracks[j], current.tracks[i]];
      changed();
      renderSongs();
    };
    tr.querySelector(".up").onclick = () => move(-1);
    tr.querySelector(".down").onclick = () => move(1);
    tr.querySelector(".rm").onclick = () => (current.tracks.splice(i, 1), changed(), renderSongs());
    body.append(tr);
  });
  const total = current.tracks.reduce((s, t) => s + (t.seconds || 0), 0);
  $("song-count").textContent = current.tracks.length ? `${current.tracks.length} · ${clock(total)}` : "";
  $("drop-hint").hidden = current.tracks.length > 0;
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
      const bytes = await file.arrayBuffer();
      const tags = readTags(bytes, file.name);
      const audio = await decode(bytes);
      current.tracks.push({ src: "new", blob: file, title: tags.title, artist: tags.artist, seconds: audio.duration, gain_db: loudnessGain(audio) });
      added++;
    } catch {
      failed.push(file.name);
    }
  }
  busy = false;
  if (added) changed();
  renderSongs();
  setStatus(failed.length ? `Not added (not audio this can read): ${failed.join(", ")}` : `${added} song${added === 1 ? "" : "s"} added. Save to keep them.`, failed.length > 0);
}

async function chooseLogo(file) {
  try {
    const l = await logo(file);
    current.logo = l.bytes;
    current.logoUrl = l.url;
    $("logo-img").src = l.url;
    $("logo-hint").hidden = true;
    changed();
  } catch {
    setStatus(`${file.name} is not an image this can read`, true);
  }
}

// ----------------------------------------------------------------- save

async function save() {
  if (!current || busy) return;
  const name = $("name").value.trim();
  if (!name) return setStatus("Give the station a name first.", true), $("name").focus();
  if (!current.tracks.length) return setStatus("Add at least one song first.", true);
  busy = true;
  $("save").disabled = true;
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
      if (t.src === "existing") await invoke("keep_file", { token, from: t.file, to: file });
      else await send(token, file, wav(await decode(await t.blob.arrayBuffer())));
      const entry = { file, title: t.title.trim(), artist: t.artist.trim(), seconds: Math.round(t.seconds * 100) / 100 };
      if (t.gain_db) entry.gain_db = t.gain_db;
      if (t.kind && t.kind !== "song") entry.kind = t.kind;
      tracks.push(entry);
    }
    // What the editor does not show (volume, the game object) is kept.
    const station = { ...current.base, format: 1, name, order: $("shuffle").checked ? "shuffle" : "in_order", tracks };
    if (logoFile) station.logo = logoFile;
    else delete station.logo;
    const folder = await invoke("commit_save", { token, station: JSON.stringify(station) });
    token = null;
    await refresh(folder);
    await open(folder);
    setStatus("Saved. The game picks it up the next time it starts.");
  } catch (e) {
    if (token !== null) await invoke("cancel_save", { token });
    setStatus(`Not saved: ${e}`, true);
  } finally {
    busy = false;
    $("save").disabled = false;
  }
}

function send(token, path, bytes) {
  return invoke("write_file", bytes, { headers: { "x-token": String(token), "x-path": path } });
}

async function remove() {
  if (!current?.folder || busy) return;
  if (!(await ask(`Delete "${current.name}" and its songs from the mods folder? Your original music files are not touched.`, "Delete"))) return;
  try {
    await invoke("delete_station", { folder: current.folder });
    current = null;
    $("editor").hidden = true;
    await refresh();
  } catch (e) {
    setStatus(String(e), true);
  }
}

// --------------------------------------------------------------- helpers

function setStatus(text, bad = false) {
  const s = $("status");
  s.textContent = text;
  s.style.color = bad ? "var(--danger)" : "";
}

function ask(text, yes) {
  return new Promise((done) => {
    $("modal-text").textContent = text;
    $("modal-yes").textContent = yes;
    $("modal").hidden = false;
    const end = (v) => (($("modal").hidden = true), done(v));
    $("modal-yes").onclick = () => end(true);
    $("modal-no").onclick = () => end(false);
  });
}

// ---------------------------------------------------------------- wiring

$("new").onclick = $("new-2").onclick = () => guard(newStation);
$("change-mods").onclick = () => guard(() => chooseMods());
$("name").oninput = () => changed();
$("shuffle").onchange = () => changed();
$("logo-file").onchange = (e) => e.target.files[0] && chooseLogo(e.target.files[0]);
$("add-songs").onchange = (e) => (addSongs(e.target.files), (e.target.value = ""));
$("save").onclick = save;
$("delete").onclick = remove;
document.addEventListener("dragover", (e) => (e.preventDefault(), document.body.classList.add("dragging")));
document.addEventListener("dragleave", (e) => e.target === document.documentElement && document.body.classList.remove("dragging"));
document.addEventListener("drop", (e) => {
  e.preventDefault();
  document.body.classList.remove("dragging");
  const files = [...e.dataTransfer.files];
  const image = files.find((f) => f.type.startsWith("image/"));
  if (image && current) chooseLogo(image);
  const audio = files.filter((f) => !f.type.startsWith("image/"));
  if (audio.length) addSongs(audio);
});
window.addEventListener("beforeunload", (e) => current?.dirty && e.preventDefault());

start().catch((e) => setStatus(String(e), true));
