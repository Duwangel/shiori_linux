import { el } from "../dom.js";
import { fileUrl, invoke, listen } from "../tauri.js";
import { show } from "../router.js";
import { ask, call, toast } from "../ui.js";
import { t } from "../i18n.js";

const RATIOS = [
  ["free", "Free", null],
  ["16:9", "16:9", 16 / 9],
  ["1:1", "1:1", 1],
  ["9:16", "9:16", 9 / 16],
  ["4:3", "4:3", 4 / 3],
];
const WIDTHS = [0, 1920, 1280, 1080, 960, 720, 480, 360];
const LIMITS = [
  ["0", "No limit"],
  ["10", "10 MB (Discord)"],
  ["25", "25 MB"],
  ["50", "50 MB"],
];
const MIN_LENGTH = 0.3;
const MAX_ANIMATED = 60;
const MIN_CROP = 0.04;
const CAPTION_MAX = 120;
const MB = 1024 * 1024;

const clamp = (value, min, max) => Math.min(max, Math.max(min, value));
const even = (n) => n - (n % 2);
const megabytes = (bytes) => `${(bytes / MB).toFixed(1)} MB`;

function wrapLines(ctx, text, maxWidth) {
  const lines = [];
  for (const paragraph of text.split("\n")) {
    let line = "";
    for (const char of paragraph) {
      const next = line + char;
      if (ctx.measureText(next).width <= maxWidth || !line) {
        line = next;
        continue;
      }
      const space = line.lastIndexOf(" ");
      if (space > 0 && char !== " ") {
        lines.push(line.slice(0, space));
        line = line.slice(space + 1) + char;
      } else {
        lines.push(line.trimEnd());
        line = char === " " ? "" : char;
      }
    }
    lines.push(line);
  }
  return lines.filter((line, i) => line || i < lines.length - 1);
}

function captionImage(text, width, height, style = "subtitle", scale = 1) {
  const banner = style === "banner";
  const size = Math.max(12, Math.round((banner ? width * 0.075 : Math.min(width, height) * 0.065) * scale));
  const family = getComputedStyle(document.body).fontFamily || "sans-serif";
  const font = `800 ${size}px ${family}`;
  const canvas = document.createElement("canvas");
  const ctx = canvas.getContext("2d");
  ctx.font = font;
  const lines = wrapLines(ctx, text, width * 0.9);
  const lineHeight = Math.round(size * 1.25);
  const pad = banner ? size * 0.55 : size * 0.3;
  canvas.width = width;
  canvas.height = Math.ceil(lines.length * lineHeight + pad * 2 - (lineHeight - size));
  if (banner) {
    ctx.fillStyle = "#ffffff";
    ctx.fillRect(0, 0, canvas.width, canvas.height);
  }
  ctx.font = font;
  ctx.textAlign = "center";
  ctx.textBaseline = "top";
  ctx.lineJoin = "round";
  ctx.lineWidth = Math.max(2, size * 0.18);
  ctx.strokeStyle = "rgba(0, 0, 0, 0.85)";
  ctx.fillStyle = banner ? "#000000" : "#ffffff";
  lines.forEach((line, i) => {
    const y = pad + i * lineHeight;
    if (!banner) {
      ctx.strokeText(line, width / 2, y);
    }
    ctx.fillText(line, width / 2, y);
  });
  return canvas.toDataURL("image/png");
}

function clock(seconds) {
  const safe = Math.max(0, seconds || 0);
  const minutes = Math.floor(safe / 60);
  const rest = safe - minutes * 60;
  return `${minutes}:${rest.toFixed(1).padStart(4, "0")}`;
}

function segment(options, value, onPick) {
  const box = el("div", { class: "seg" });
  const paint = (current) => {
    for (const button of box.children) {
      button.classList.toggle("on", button.dataset.v === current);
    }
  };
  for (const [key, label] of options) {
    const button = el("button", { "data-v": key }, label);
    button.onclick = () => {
      paint(key);
      onPick(key);
    };
    box.append(button);
  }
  paint(value);
  return { box, paint };
}

function drag(event, onMove, onEnd) {
  event.preventDefault();
  const move = (e) => onMove(e);
  const up = (e) => {
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", up);
    onEnd?.(e);
  };
  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", up);
}

export async function openClipEditor({ path, key, name, onDone, image = false }) {
  const status = image ? { ready: true } : await invoke("recorder_status").catch(() => ({ ready: false }));
  if (!status.ready) {
    const go = await ask(
      "Clip editor",
      t("The clip editor uses the HD recorder (about 115 MB). Download it in Settings → Screenshots first."),
      { yes: "Open settings" },
    );
    if (go) {
      show("settings", { tab: "screenshots" });
    }
    return;
  }

  const state = {
    duration: 0,
    width: 0,
    height: 0,
    start: 0,
    end: 0,
    crop: { x: 0, y: 0, w: 1, h: 1 },
    ratio: "free",
    format: image ? "png" : "mp4",
    size: 0,
    fps: 15,
    audio: true,
    busy: false,
    limit: 0,
    blur: null,
    fit: false,
    caption: "",
    captionStyle: "subtitle",
    captionScale: 1,
  };

  const video = image
    ? el("img", { src: fileUrl(path), alt: "", draggable: "false" })
    : el("video", { src: fileUrl(path), preload: "auto", playsinline: true, disablepictureinpicture: true });
  const cropBox = el(
    "div",
    { class: "ce-crop" },
    ...["nw", "ne", "sw", "se"].map((corner) => el("i", { class: `ce-handle ${corner}`, "data-corner": corner })),
  );
  const blurBox = el(
    "div",
    { class: "ce-blur", hidden: true },
    ...["nw", "ne", "sw", "se"].map((corner) => el("i", { class: `ce-handle ${corner}`, "data-corner": corner })),
  );
  const captionPreview = el("div", { class: "ce-caption", hidden: true });
  const frame = el("div", { class: "ce-frame" }, video, cropBox, blurBox, captionPreview);
  const stage = el("div", { class: "ce-stage" }, frame);

  const range = el("div", { class: "ce-range" });
  const startHandle = el("i", { class: "ce-trim start", title: t("Start") });
  const endHandle = el("i", { class: "ce-trim end", title: t("End") });
  const playhead = el("i", { class: "ce-playhead" });
  const track = el("div", { class: "ce-track" }, range, startHandle, endHandle, playhead);
  const playButton = el("button", { class: "btn secondary ce-play", title: t("Play / pause (Space)") }, "▶");
  const timeLabel = el("span", { class: "ce-time" });
  const timeline = el(
    "div",
    { class: "ce-timeline", hidden: image },
    playButton,
    track,
    timeLabel,
  );

  const info = el("div", { class: "ce-info muted small-text" });
  const note = el("div", { class: "hint-text ce-note" });
  const progressFill = el("i");
  const progressText = el("span", { class: "muted small-text" });
  const progress = el("div", { class: "ce-progress", hidden: true }, el("div", { class: "bar" }, progressFill), progressText);
  const exportButton = el("button", { class: "btn" }, "Export");
  const cancelButton = el("button", { class: "btn secondary", hidden: true }, "Cancel");

  const ratioSeg = segment(
    RATIOS.map(([value, label]) => [value, t(label)]),
    state.ratio,
    (value) => {
      state.ratio = value;
      fitRatio();
      paint();
    },
  );
  const resetCrop = el("button", { class: "link small-text" }, "Reset crop");
  resetCrop.onclick = () => {
    state.ratio = "free";
    ratioSeg.paint("free");
    state.crop = { x: 0, y: 0, w: 1, h: 1 };
    state.fit = false;
    fitBox.checked = false;
    paint();
  };

  const fitBox = el("input", { type: "checkbox" });
  fitBox.onchange = () => {
    state.fit = fitBox.checked;
    if (state.fit) {
      state.crop = { x: 0, y: 0, w: 1, h: 1 };
    } else {
      fitRatio();
    }
    paint();
  };
  const fitField = el(
    "label",
    { class: "ce-check", title: t("Blurred bars fill the rest instead of cutting the picture.") },
    fitBox,
    el("span", {}, t("Keep the whole picture")),
  );

  const blurButton = el("button", { class: "btn secondary small" }, t("Blur a spot"));
  blurButton.onclick = () => {
    state.blur = state.blur ? null : { x: 0.375, y: 0.4, w: 0.25, h: 0.2 };
    paint();
  };
  const blurField = el(
    "div",
    { class: "ce-field" },
    el("span", { class: "ce-label" }, t("Hide")),
    blurButton,
    el("span", { class: "hint-text" }, t("Drag the dashed box over a spoiler, a name or anything you want to hide.")),
  );

  const captionInput = el("input", { type: "text", maxlength: String(CAPTION_MAX), placeholder: t("Text shown at the bottom") });
  captionInput.oninput = () => {
    state.caption = captionInput.value;
    paint();
  };
  const styleSeg = segment(
    [
      ["subtitle", t("Subtitle")],
      ["banner", t("Meme")],
    ],
    state.captionStyle,
    (value) => {
      state.captionStyle = value;
      captionInput.placeholder = t(value === "banner" ? "Text shown at the top" : "Text shown at the bottom");
      paint();
    },
  );
  const sizeValue = el("span", { class: "ce-size-value" }, "100%");
  const sizeSlider = el("input", { type: "range", min: "50", max: "200", step: "10", value: "100" });
  sizeSlider.oninput = () => {
    state.captionScale = Number(sizeSlider.value) / 100;
    sizeValue.textContent = `${sizeSlider.value}%`;
    paint();
  };
  const captionField = el(
    "div",
    { class: "ce-field" },
    el("span", { class: "ce-label" }, t("Caption")),
    captionInput,
    styleSeg.box,
    el("label", { class: "ce-size" }, el("span", {}, t("Text size")), sizeSlider, sizeValue),
  );

  const limitSelect = el(
    "select",
    {},
    ...LIMITS.map(([value, label]) => el("option", { value, selected: value === "0" }, t(label))),
  );
  limitSelect.onchange = () => {
    state.limit = Number(limitSelect.value);
    paint();
  };
  const limitField = el("div", { class: "ce-field" }, el("span", { class: "ce-label" }, t("Max size")), limitSelect);

  const fpsField = el("div", { class: "ce-field" });
  const audioField = el("label", { class: "ce-check" });
  const audioBox = el("input", { type: "checkbox", checked: true });
  audioBox.onchange = () => {
    state.audio = audioBox.checked;
  };
  audioField.append(audioBox, el("span", {}, t("Keep the sound")));

  const fpsSeg = segment(
    [
      ["10", "10 fps"],
      ["15", "15 fps"],
      ["24", "24 fps"],
    ],
    String(state.fps),
    (value) => {
      state.fps = Number(value);
      paint();
    },
  );
  fpsField.append(el("span", { class: "ce-label" }, t("Smoothness")), fpsSeg.box);

  const formatSeg = segment(
    image
      ? [
          ["png", "PNG"],
          ["jpg", "JPG"],
          ["webp", "WebP"],
          ["gif", "GIF"],
        ]
      : [
          ["mp4", "MP4"],
          ["gif", "GIF"],
          ["webp", "WebP"],
          ["mp3", t("Audio")],
        ],
    state.format,
    (value) => {
      state.format = value;
      if (!image && value !== "mp4" && !state.size) {
        state.size = 480;
        sizeSelect.value = "480";
      }
      paint();
    },
  );

  const sizeSelect = el("select", {});
  sizeSelect.onchange = () => {
    state.size = Number(sizeSelect.value);
    paint();
  };

  const cropField = el("div", { class: "ce-field" }, el("span", { class: "ce-label" }, t("Crop")), ratioSeg.box, fitField, resetCrop);
  const widthField = el("div", { class: "ce-field" }, el("span", { class: "ce-label" }, t("Width")), sizeSelect);
  const cropHint = el(
    "div",
    { class: "hint-text" },
    image ? "Drag the white box to crop." : "Drag the white box to crop. Space plays, I and O set the start and the end.",
  );
  const side = el(
    "aside",
    { class: "ce-side" },
    el("div", { class: "ce-field" }, el("span", { class: "ce-label" }, t("Format")), formatSeg.box),
    cropField,
    blurField,
    captionField,
    widthField,
    fpsField,
    audioField,
    limitField,
    info,
    note,
    el("div", { class: "ce-grow" }),
    cropHint,
    progress,
    el("div", { class: "row ce-actions" }, cancelButton, exportButton),
  );

  const closeButton = el("button", { class: "btn secondary small", title: t("Close (Esc)") }, "✕");
  const dialog = el(
    "dialog",
    { class: "clip-editor" },
    el(
      "div",
      { class: "ce-shell" },
      el("header", { class: "ce-head" }, el("b", {}, t(image ? "Edit image" : "Edit clip")), el("span", { class: "muted small-text ce-name" }, name || ""), closeButton),
      el("div", { class: "ce-main" }, el("div", { class: "ce-left" }, stage, timeline), side),
    ),
  );

  let stopProgress = null;
  let frameLoop = 0;
  let resizeObserver = null;

  const cropPixels = () => {
    const { x, y, w, h } = state.crop;
    if (x <= 0.001 && y <= 0.001 && w >= 0.999 && h >= 0.999) {
      return null;
    }
    const px = Math.round(x * state.width);
    const py = Math.round(y * state.height);
    return {
      x: px,
      y: py,
      width: Math.min(state.width - px, Math.round(w * state.width)),
      height: Math.min(state.height - py, Math.round(h * state.height)),
    };
  };

  const blurPixels = () => {
    if (!state.blur) {
      return null;
    }
    const { x, y, w, h } = state.blur;
    const px = Math.round(x * state.width);
    const py = Math.round(y * state.height);
    return {
      x: px,
      y: py,
      width: Math.max(16, Math.min(state.width - px, Math.round(w * state.width))),
      height: Math.max(16, Math.min(state.height - py, Math.round(h * state.height))),
    };
  };

  const fitRatioValue = () => (state.fit ? RATIOS.find(([value]) => value === state.ratio)?.[2] || null : null);

  const baseSize = () => {
    const crop = cropPixels();
    const width = crop ? crop.width : state.width;
    const height = crop ? crop.height : state.height;
    const ratio = fitRatioValue();
    if (!ratio || !width || !height) {
      return { width, height };
    }
    return ratio < width / height
      ? { width: even(width), height: even(Math.round(width / ratio)) }
      : { width: even(Math.round(height * ratio)), height: even(height) };
  };

  const outputSize = () => {
    const { width, height } = baseSize();
    if (!state.size || state.size >= width) {
      return { width, height, scaled: 0 };
    }
    return { width: state.size, height: Math.round((height * state.size) / width), scaled: state.size };
  };

  function fillSizes() {
    const full = baseSize().width;
    const options = WIDTHS.filter((w) => w === 0 || w < full);
    if (!options.includes(state.size)) {
      state.size = state.format === "mp4" || image ? 0 : options.find((w) => w && w <= 480) || 0;
    }
    sizeSelect.replaceChildren(
      ...options.map((w) =>
        el(
          "option",
          { value: String(w), selected: w === state.size },
          w ? t("{n} px wide", { n: w }) : t("Original ({n} px)", { n: full }),
        ),
      ),
    );
  }

  function fitRatio() {
    const ratio = RATIOS.find(([value]) => value === state.ratio)?.[2];
    if (!ratio) {
      state.fit = false;
      fitBox.checked = false;
    }
    if (!ratio || !state.width || state.fit) {
      return;
    }
    const sourceRatio = state.width / state.height;
    let w = 1;
    let h = sourceRatio / ratio;
    if (h > 1) {
      h = 1;
      w = ratio / sourceRatio;
    }
    const { x, y, w: oldW, h: oldH } = state.crop;
    const cx = x + oldW / 2;
    const cy = y + oldH / 2;
    state.crop = { x: clamp(cx - w / 2, 0, 1 - w), y: clamp(cy - h / 2, 0, 1 - h), w, h };
  }

  let reserve = 0;

  function layout() {
    if (!state.width) {
      return;
    }
    const space = 24;
    const scale = Math.min((stage.clientWidth - space) / state.width, (stage.clientHeight - space - reserve) / state.height);
    frame.style.width = `${Math.floor(state.width * scale)}px`;
    frame.style.height = `${Math.floor(state.height * scale)}px`;
    frame.style.marginTop = `${reserve}px`;
  }

  function makeRoom(needed, again) {
    if (Math.abs(needed - reserve) <= 1) {
      return;
    }
    reserve = needed;
    layout();
    if (again) {
      paintCaption(false);
    }
  }

  function paintCaption(again = true) {
    const text = state.caption.trim();
    const audio = state.format === "mp3";
    captionPreview.hidden = !text || audio;
    if (captionPreview.hidden) {
      makeRoom(0, false);
      return;
    }
    const area = state.fit ? { x: 0, y: 0, w: 1, h: 1 } : state.crop;
    const shownWidth = frame.clientWidth * area.w;
    const shownHeight = frame.clientHeight * area.h;
    const banner = state.captionStyle === "banner";
    captionPreview.textContent = text;
    captionPreview.classList.toggle("is-banner", banner);
    Object.assign(captionPreview.style, {
      left: `${area.x * 100}%`,
      width: `${area.w * 100}%`,
      top: banner ? `${area.y * 100}%` : "",
      bottom: banner ? "" : `${(1 - area.y - area.h) * 100 + area.h * 4}%`,
      transform: banner ? "translateY(-100%)" : "",
      fontSize: `${Math.max(9, (banner ? shownWidth * 0.075 : Math.min(shownWidth, shownHeight) * 0.065) * state.captionScale)}px`,
    });
    const above = area.y * frame.clientHeight;
    makeRoom(banner ? Math.max(0, Math.ceil(captionPreview.offsetHeight - above)) : 0, again);
  }

  function paint() {
    const { x, y, w, h } = state.crop;
    Object.assign(cropBox.style, { left: `${x * 100}%`, top: `${y * 100}%`, width: `${w * 100}%`, height: `${h * 100}%` });
    const audio = state.format === "mp3";
    const ratioPicked = state.ratio !== "free";
    cropBox.hidden = audio || state.fit;
    blurBox.hidden = audio || !state.blur;
    if (state.blur) {
      const b = state.blur;
      Object.assign(blurBox.style, { left: `${b.x * 100}%`, top: `${b.y * 100}%`, width: `${b.w * 100}%`, height: `${b.h * 100}%` });
    }
    blurButton.textContent = t(state.blur ? "Remove the blur" : "Blur a spot");
    fitField.hidden = !ratioPicked;
    for (const field of [cropField, blurField, captionField, widthField, cropHint]) {
      field.hidden = audio;
    }
    paintCaption();
    if (state.duration) {
      const a = (state.start / state.duration) * 100;
      const b = (state.end / state.duration) * 100;
      Object.assign(range.style, { left: `${a}%`, width: `${b - a}%` });
      startHandle.style.left = `${a}%`;
      endHandle.style.left = `${b}%`;
    }
    const length = state.end - state.start;
    timeLabel.textContent = `${clock(state.start)} – ${clock(state.end)} · ${length.toFixed(1)} s`;
    const animated = !image && (state.format === "gif" || state.format === "webp");
    fpsField.hidden = !animated;
    audioField.hidden = state.format !== "mp4";
    limitField.hidden = image;
    fillSizes();
    const size = outputSize();
    info.textContent = audio
      ? `${t("Sound only")} · ${length.toFixed(1)} s`
      : image
        ? `${size.width} × ${size.height}`
        : `${size.width} × ${size.height} · ${length.toFixed(1)} s`;
    const tooLong = animated && length > MAX_ANIMATED;
    note.textContent = tooLong
      ? t("GIF and WebP can be 60 seconds at most. Trim the clip first.")
      : animated && length > 15
        ? t("Long GIFs get big. WebP is much smaller for the same quality.")
        : image && state.format === "gif"
          ? t("Send it on Discord, then click the star on it to keep it in your GIF favorites.")
          : "";
    note.classList.toggle("error-text", tooLong);
    exportButton.disabled = state.busy || tooLong || (!image && length < MIN_LENGTH);
  }

  function tick() {
    if (state.duration && !image) {
      if (!video.paused && video.currentTime >= state.end) {
        video.currentTime = state.start;
      }
      playhead.style.left = `${(video.currentTime / state.duration) * 100}%`;
    }
    frameLoop = requestAnimationFrame(tick);
  }

  function togglePlay() {
    if (image) {
      return;
    }
    if (video.paused) {
      if (video.currentTime < state.start || video.currentTime >= state.end - 0.05) {
        video.currentTime = state.start;
      }
      video.play().catch(() => {});
    } else {
      video.pause();
    }
  }

  video.addEventListener("play", () => (playButton.textContent = "❚❚"));
  video.addEventListener("pause", () => (playButton.textContent = "▶"));
  playButton.onclick = togglePlay;
  video.onclick = togglePlay;

  const timeAt = (clientX) => {
    const box = track.getBoundingClientRect();
    return clamp((clientX - box.left) / box.width, 0, 1) * state.duration;
  };

  track.addEventListener("pointerdown", (event) => {
    if (event.target === startHandle || event.target === endHandle || !state.duration) {
      return;
    }
    const seek = (e) => {
      video.currentTime = clamp(timeAt(e.clientX), state.start, state.end);
    };
    seek(event);
    drag(event, seek);
  });

  const trimDrag = (which) => (event) => {
    if (!state.duration) {
      return;
    }
    video.pause();
    drag(event, (e) => {
      const at = timeAt(e.clientX);
      if (which === "start") {
        state.start = clamp(at, 0, state.end - MIN_LENGTH);
        video.currentTime = state.start;
      } else {
        state.end = clamp(at, state.start + MIN_LENGTH, state.duration);
        video.currentTime = state.end;
      }
      paint();
    });
  };
  startHandle.addEventListener("pointerdown", trimDrag("start"));
  endHandle.addEventListener("pointerdown", trimDrag("end"));

  const movable = (element, get, set, lockedRatio) =>
    element.addEventListener("pointerdown", (event) => {
      const corner = event.target.dataset?.corner;
      const box = frame.getBoundingClientRect();
      const begin = { ...get(), px: event.clientX, py: event.clientY };
      const ratio = lockedRatio();
      const frameRatio = state.width / state.height;
      drag(event, (e) => {
        const dx = (e.clientX - begin.px) / box.width;
        const dy = (e.clientY - begin.py) / box.height;
        if (!corner) {
          set({ ...get(), x: clamp(begin.x + dx, 0, 1 - begin.w), y: clamp(begin.y + dy, 0, 1 - begin.h) });
          paint();
          return;
        }
        const left = corner.includes("w");
        const top = corner.includes("n");
        const anchorX = left ? begin.x + begin.w : begin.x;
        const anchorY = top ? begin.y + begin.h : begin.y;
        let w = clamp(left ? begin.w - dx : begin.w + dx, MIN_CROP, left ? anchorX : 1 - anchorX);
        let h = clamp(top ? begin.h - dy : begin.h + dy, MIN_CROP, top ? anchorY : 1 - anchorY);
        if (ratio) {
          const wanted = ratio / frameRatio;
          if (w / h > wanted) {
            w = h * wanted;
          } else {
            h = w / wanted;
          }
          const maxW = left ? anchorX : 1 - anchorX;
          const maxH = top ? anchorY : 1 - anchorY;
          if (w > maxW) {
            w = maxW;
            h = w / wanted;
          }
          if (h > maxH) {
            h = maxH;
            w = h * wanted;
          }
        }
        set({ x: left ? anchorX - w : anchorX, y: top ? anchorY - h : anchorY, w, h });
        paint();
      });
    });

  movable(
    cropBox,
    () => state.crop,
    (rect) => (state.crop = rect),
    () => RATIOS.find(([value]) => value === state.ratio)?.[2],
  );
  movable(
    blurBox,
    () => state.blur,
    (rect) => (state.blur = rect),
    () => null,
  );

  function setBusy(busy) {
    state.busy = busy;
    progress.hidden = !busy;
    cancelButton.hidden = !busy;
    for (const control of side.querySelectorAll("button:not(.ce-keep), select, input")) {
      if (control !== cancelButton) {
        control.disabled = busy;
      }
    }
    closeButton.disabled = busy;
    paint();
  }

  exportButton.onclick = async () => {
    if (!image) {
      video.pause();
    }
    progressFill.style.width = "0%";
    progressText.textContent = t("Exporting… {n}%", { n: 0 });
    setBusy(true);
    stopProgress = await listen("clip-export-progress", ({ payload }) => {
      progressFill.style.width = `${payload.percent}%`;
      progressText.textContent = t("Exporting… {n}%", { n: payload.percent });
    });
    try {
      const output = await call(image ? "edit_image" : "export_clip", {
        key,
        path,
        edit: {
          start: state.start,
          end: state.end,
          crop: cropPixels(),
          format: state.format,
          width: outputSize().scaled,
          fps: state.fps,
          audio: state.format === "mp3" || state.audio,
          source_width: state.width,
          source_height: state.height,
          blur: state.format === "mp3" ? null : blurPixels(),
          fit: state.format === "mp3" ? null : fitRatioValue(),
          caption:
            state.format !== "mp3" && state.caption.trim()
              ? captionImage(state.caption.trim(), outputSize().width, outputSize().height, state.captionStyle, state.captionScale)
              : null,
          max_mb: image ? null : state.limit || null,
          caption_style: state.captionStyle,
        },
      });
      const name = output.path.split(/[\\/]/).pop();
      if (state.limit && output.bytes > state.limit * MB) {
        toast(t("Saved {name}, but it's still {size}. Trim the clip or try WebP.", { name, size: megabytes(output.bytes) }), {
          error: true,
        });
      } else {
        toast(t("Saved {name} ({size})", { name, size: megabytes(output.bytes) }));
      }
      if (state.format === "mp3") {
        invoke("show_in_folder", { path: output.path }).catch(() => {});
      }
      close();
      onDone?.(output.path);
    } catch {
      setBusy(false);
    } finally {
      stopProgress?.();
      stopProgress = null;
    }
  };
  cancelButton.onclick = () => invoke("cancel_clip_export");

  function onKey(event) {
    if (image || event.target.matches?.("input, select, textarea")) {
      return;
    }
    if (event.key === " ") {
      event.preventDefault();
      togglePlay();
    } else if (event.key === "i" || event.key === "I") {
      state.start = clamp(video.currentTime, 0, state.end - MIN_LENGTH);
      paint();
    } else if (event.key === "o" || event.key === "O") {
      state.end = clamp(video.currentTime, state.start + MIN_LENGTH, state.duration);
      paint();
    }
  }

  function close() {
    cancelAnimationFrame(frameLoop);
    resizeObserver?.disconnect();
    document.removeEventListener("keydown", onKey);
    if (!image) {
      video.pause();
      video.removeAttribute("src");
      video.load();
    }
    dialog.close();
    dialog.remove();
  }

  dialog.addEventListener("cancel", (event) => {
    event.preventDefault();
    if (!state.busy) {
      close();
    }
  });
  closeButton.onclick = () => !state.busy && close();

  video.addEventListener(
    image ? "load" : "loadedmetadata",
    () => {
      state.duration = image ? 0 : video.duration || 0;
      state.width = image ? video.naturalWidth : video.videoWidth;
      state.height = image ? video.naturalHeight : video.videoHeight;
      state.end = state.duration;
      layout();
      paint();
    },
    { once: true },
  );

  document.body.append(dialog);
  dialog.showModal();
  document.addEventListener("keydown", onKey);
  resizeObserver = new ResizeObserver(layout);
  resizeObserver.observe(stage);
  frameLoop = requestAnimationFrame(tick);
  paint();
}
