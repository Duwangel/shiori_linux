import { $, el, html, template } from "../dom.js";
import { formatPlaytime, lengthText, readingProgress } from "../format.js";
import { fileUrl } from "../tauri.js";
import { register, show } from "../router.js";
import { store, subscribe } from "../store.js";
import { call, confirmButton, openDialog, segmented, setCover, toast, toggle } from "../ui.js";
import { t } from "../i18n.js";

const TEMPLATE = await template("home");

let root;
const part = (id) => $(`[data-id="${id}"]`, root);

function build(container) {
  root = container;
  root.append(html(TEMPLATE));

  part("change-cover").onclick = () => show("cover", { key: store.snapshot.key });
  part("wrong-vn").onclick = explainWrongVn;
  part("open-game").onclick = () => show("game", { key: store.snapshot.key });
  part("set-section").onclick = editSection;
  part("section").onclick = () => store.snapshot.section_type === "manual" && editSection();
  part("refresh").onclick = fillWindows;
  part("window").onchange = (event) => {
    const changes = { manual_target: { exe: event.target.value, title_contains: "" } };
    call("update_settings", { changes });
  };

  subscribe("snapshot", renderSnapshot);
  subscribe("status", renderStatus);
  subscribe("settings", renderDetection);

  renderSnapshot(store.snapshot);
  renderStatus(store.status);
  renderDetection();
}

function renderSnapshot(snap) {
  const detected = !!snap.detected;

  part("card").hidden = !detected;
  part("empty").hidden = detected;
  part("paused").hidden = !snap.paused;
  part("idle").hidden = !(detected && snap.idle && !snap.paused);
  renderProcess(snap);

  if (!detected) {
    return;
  }

  part("title").textContent = snap.game_name || snap.raw_title;
  part("sub").textContent = [snap.engine_name, snap.exe].filter(Boolean).join("  ·  ");
  const newGame = !!snap.emulator && !snap.vn;
  part("emu-hint").hidden = !newGame;
  part("emu-hint").textContent = newGame
    ? t("New {emulator} game: pick it with “Change VN / cover…” to give it its name and cover.", {
        emulator: snap.emulator,
      })
    : "";
  const manual = snap.section_type === "manual";
  part("section").hidden = !snap.section_label;
  part("section").textContent = snap.section_label;
  part("section").classList.toggle("editable", manual);
  part("section").title = manual ? t("Set by you — click to change") : t("Read from the window title");
  part("set-section").hidden = !!snap.section_label;
  const length = snap.vn?.length_minutes;
  const percent = readingProgress(snap.playtime_seconds, length);
  const shownPercent = percent !== null && percent < 100 ? `  ·  ${percent}%` : "";
  part("time").textContent =
    t("{time} read", { time: formatPlaytime(snap.playtime_seconds) }) + shownPercent;
  part("time").title =
    percent === null ? "" : t("Average length on VNDB: {length}", { length: lengthText(length) });

  const cover = snap.cover || {};
  setCover(part("cover"), { path: cover.local_path, nsfw: cover.nsfw, label: snap.game_name });

  const hidden = cover.nsfw && !store.settings.allow_nsfw_covers;
  const backdrop = cover.local_path && !hidden ? `url("${fileUrl(cover.local_path)}")` : "none";
  part("backdrop").style.backgroundImage = backdrop;

  const vn = snap.vn;
  part("vndb").hidden = !vn;
  part("vndb").onclick = () => call("open_url", { url: `https://vndb.org/${vn.id}` });

  renderActivity(snap);
}

async function editSection() {
  const snap = store.snapshot;
  const current = snap.section_type === "manual" ? snap.section_label : "";
  const input = el("input", {
    type: "text",
    class: "wide",
    value: current,
    placeholder: "Yoshino Route, Chapter 3…",
    maxlength: 100,
  });

  const answer = await openDialog({
    title: "Route / chapter",
    body: el(
      "div",
      { style: { display: "grid", gap: "12px" } },
      el(
        "p",
        { class: "muted" },
        "The window title doesn't say where you are. Type it here and it's shown on Discord. " +
          "Anything read from the title later takes over.",
      ),
      input,
    ),
    actions: [
      current && { label: "Clear", kind: "secondary", value: "clear" },
      { label: "Cancel", kind: "secondary", value: null },
      { label: "Save", value: "save" },
    ].filter(Boolean),
    onOpen: (finish) => {
      input.focus();
      input.select();
      input.onkeydown = (event) => {
        if (event.key === "Enter") {
          finish("save");
        }
      };
    },
  });

  if (!answer) {
    return;
  }
  const section = answer === "clear" ? "" : input.value.trim();
  await call("update_game", { key: snap.key, fields: { section } });
}

async function explainWrongVn() {
  const paragraph = (text) => el("p", { class: "muted" }, text);

  const answer = await openDialog({
    title: "Wrong VN or cover?",
    body: el(
      "div",
      { style: { display: "grid", gap: "12px" } },
      paragraph(
        "The VN is guessed from the window title and the .exe name. Some games share one " +
          "launcher or a series name (Bishoujo Mangekyou has many entries, for example), " +
          "so the first match on VNDB isn't always the one you're reading.",
      ),
      paragraph(
        "Click “Change VN / cover…”, search VNDB and pick the right entry: the name, " +
          "cover and VNDB link all switch to it. Your choice is remembered for this game.",
      ),
      paragraph("Only the picture is wrong? Use the Image link tab on the same page."),
    ),
    actions: [
      { label: "Close", kind: "secondary", value: null },
      { label: "Pick the right VN…", value: "pick" },
    ],
  });

  if (answer === "pick") {
    show("cover", { key: store.snapshot.key });
  }
}

function renderProcess(snap) {
  part("process").hidden = !snap.detected;
  if (!snap.detected) {
    return;
  }

  part("process-name").textContent = snap.exe;
  part("not-vn").hidden = !!snap.emulator;
  confirmButton(part("not-vn"), "Not a VN", async () => {
    await call("not_a_vn", { exe: snap.exe });
    toast(t("{exe} won't be detected again", { exe: snap.exe }));
  });
}

function whyNothingShared(snap) {
  if (snap.paused) {
    return "Paused: nothing is shared.";
  }
  if (snap.idle) {
    return "Idle: nothing is shared until the VN is back in front.";
  }
  if (snap.privacy === "off") {
    return "This VN is set to share nothing on Discord.";
  }
  return "Nothing is shared.";
}

function renderActivity(snap) {
  const box = part("activity");
  const activity = snap.activity;

  if (!activity) {
    box.replaceChildren(el("div", { class: "muted" }, whyNothingShared(snap)));
    return;
  }

  const cover = snap.cover || {};
  const showsCover = activity.large_image && activity.large_image === cover.discord_image;
  const picture = el("div", { class: "cover thumb" });
  setCover(picture, { path: showsCover ? cover.local_path : "", label: activity.name });

  const buttons = (activity.buttons || []).map(([label, url]) =>
    el("button", { class: "btn secondary small", onclick: () => call("open_url", { url }) }, label),
  );

  const lines = el(
    "div",
    { class: "lines" },
    el("b", {}, activity.name),
    activity.details && el("span", { class: "muted" }, activity.details),
    activity.state && el("span", { class: "muted" }, activity.state),
    activity.start && el("span", { class: "elapsed", "data-start": activity.start }),
    buttons,
  );

  box.replaceChildren(el("div", { class: "activity" }, picture, lines));
  tickElapsed();
}

function tickElapsed() {
  const pad = (n) => String(n).padStart(2, "0");

  for (const node of document.querySelectorAll(".elapsed[data-start]")) {
    const seconds = Math.max(0, Math.floor(Date.now() / 1000) - Number(node.dataset.start));
    const hours = Math.floor(seconds / 3600);
    const minutes = Math.floor((seconds % 3600) / 60);
    const clock = hours ? `${hours}:${pad(minutes)}` : `${minutes}`;
    node.textContent = t("{clock} elapsed", { clock: `${clock}:${pad(seconds % 60)}` });
  }
}

setInterval(tickElapsed, 1000);

function renderStatus(status) {
  part("no-discord").hidden = !!status.discord_ok || !status.discord_msg;
  const discord = t(status.discord_msg || "connecting…");
  const lines = [status.vndb_msg, `Discord: ${discord}`];
  part("status").textContent = lines.filter(Boolean).join("   ·   ");
}

function renderDetection() {
  const mode = store.settings.detection_mode === "manual" ? "manual" : "auto";

  segmented(part("mode"), mode, (value) =>
    call("update_settings", { changes: { detection_mode: value } }),
  );
  part("mode-hint").textContent =
    mode === "auto" ? t("Finds running VN engines by itself") : t("Uses the window you pick");
  part("window").hidden = mode !== "manual";
  part("refresh").hidden = mode !== "manual";
  part("split").hidden = mode !== "manual";
  const split = toggle("Separate games by window title", store.settings.split_by_title, (on) =>
    call("update_settings", { changes: { split_by_title: on } }),
  );
  split.title = t(
    "For emulators: each game gets its own time read, cover and VNDB entry. " +
      "Known emulators (Ryujinx, yuzu, PPSSPP…) already do it by themselves.",
  );
  part("split").replaceChildren(split);

  if (mode === "manual") {
    fillWindows();
  }
}

async function fillWindows() {
  const windows = await call("list_windows");
  const current = (store.settings.manual_target || {}).exe || "";
  const seen = new Set();
  const options = [el("option", { value: "" }, "Pick the game window…")];

  for (const win of windows) {
    const exe = win.exe_path.split(/[\\/]/).pop();
    if (!exe || seen.has(exe.toLowerCase())) {
      continue;
    }
    seen.add(exe.toLowerCase());
    const selected = exe.toLowerCase() === current.toLowerCase();
    options.push(el("option", { value: exe, selected }, `${win.title}  —  ${exe}`));
  }

  if (current && !seen.has(current.toLowerCase())) {
    options.push(el("option", { value: current, selected: true }, t("{exe} (not running)", { exe: current })));
  }
  part("window").replaceChildren(...options);
}

register({ id: "home", build });
