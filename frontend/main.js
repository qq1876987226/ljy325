// 隐墨 前端逻辑
"use strict";

const app = document.getElementById("app");
const editor = document.getElementById("editor");
const wordcountEl = document.getElementById("wordcount");
const saveStateEl = document.getElementById("save-state");

const settingsBtn = document.getElementById("settings-btn");
const settingsPanel = document.getElementById("settings-panel");
const settingsClose = document.getElementById("settings-close");
const minBtn = document.getElementById("min-btn");
const closeBtn = document.getElementById("close-btn");

const tocBtn = document.getElementById("toc-btn");
const sidebar = document.getElementById("sidebar");
const chapterList = document.getElementById("chapter-list");
const newChapterBtn = document.getElementById("new-chapter-btn");

const fontSizeInput = document.getElementById("font-size");
const fontSizeVal = document.getElementById("font-size-val");
const lineHeightInput = document.getElementById("line-height");
const lineHeightVal = document.getElementById("line-height-val");
const letterSpacingInput = document.getElementById("letter-spacing");
const letterSpacingVal = document.getElementById("letter-spacing-val");
const fontColorInput = document.getElementById("font-color");
const fontFamilySelect = document.getElementById("font-family");
const boldBtn = document.getElementById("bold-btn");
const italicBtn = document.getElementById("italic-btn");
const goalInput = document.getElementById("goal-input");
const exportBtn = document.getElementById("export-btn");
const statsList = document.getElementById("stats-list");
const gitRemote = document.getElementById("git-remote");
const gitToken = document.getElementById("git-token");
const gitSaveBtn = document.getElementById("git-save-btn");
const gitSyncBtn = document.getElementById("git-sync-btn");
const gitStatus = document.getElementById("git-status");

const DEFAULT_FAMILY = '"Segoe UI", "Microsoft YaHei", system-ui, sans-serif';

let textAlpha = 1;
let goal = 3000;
let todayWords = 0;
let stealth = false;
let bold = false;
let italic = false;
let saveTimer = null;
let currentId = null;
let chapters = [];
let saving = false;
let saveAgain = false;
let dirty = false;
let alphaTimer = null;
let gitHasToken = false;

const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

function applyTextAlpha() {
  document.documentElement.style.setProperty("--text-alpha", textAlpha.toFixed(2));
}

function countChars(text) {
  return text.replace(/\s+/g, "").length;
}

function setSaveState(text) {
  saveStateEl.textContent = text;
}

function updateWordcount() {
  const n = countChars(editor.value);
  const pct = goal > 0 ? Math.round((todayWords / goal) * 100) : 0;
  wordcountEl.textContent = `本章 ${n} · 今日 ${todayWords} / ${goal} · ${pct}%`;
}

function hexToRgb(hex) {
  let h = String(hex || "").replace("#", "");
  if (h.length === 3) h = h.split("").map((c) => c + c).join("");
  if (h.length !== 6) return "220, 220, 220";
  return `${parseInt(h.substring(0, 2), 16)}, ${parseInt(h.substring(2, 4), 16)}, ${parseInt(h.substring(4, 6), 16)}`;
}

async function setSetting(key, value) {
  try {
    await invoke("set_setting", { key, value });
  } catch (err) {
    console.error("set_setting failed:", err);
  }
}

async function getSetting(key, fallback) {
  try {
    const v = await invoke("get_setting", { key });
    return v == null ? fallback : v;
  } catch (err) {
    return fallback;
  }
}

function afterEdit() {
  dirty = true;
  setSaveState("未保存");
  updateWordcount();
  clearTimeout(saveTimer);
  saveTimer = setTimeout(() => {
    save();
  }, 600);
}

function handleSmartPunct() {
  const pos = editor.selectionStart;
  const before = editor.value.slice(0, pos);
  if (before.endsWith("--")) {
    editor.setRangeText("——", pos - 2, pos, "end");
    afterEdit();
    return true;
  }
  if (before.endsWith("...")) {
    editor.setRangeText("……", pos - 3, pos, "end");
    afterEdit();
    return true;
  }
  return false;
}

async function toggleStealth() {
  stealth = !stealth;
  app.classList.toggle("stealth", stealth);
  setSetting("stealth", stealth ? "1" : "0");
  try {
    await invoke("set_window_stealth", { stealth });
  } catch (err) {
    console.error("set_window_stealth failed:", err);
  }
}

const PAIRS = {
  '"': ["“", "”"],
  "'": ["‘", "’"],
  "(": ["(", ")"],
  "[": ["[", "]"],
  "{": ["{", "}"],
  "「": ["「", "」"],
  "“": ["“", "”"],
  "‘": ["‘", "’"],
  "（": ["（", "）"],
  "《": ["《", "》"],
  "【": ["【", "】"],
};
const CLOSERS = new Set(Object.values(PAIRS).map((p) => p[1]));
CLOSERS.add('"');
CLOSERS.add("'");

function insertParagraphBreak() {
  const start = editor.selectionStart;
  const end = editor.selectionEnd;
  editor.setRangeText("\n\u3000\u3000", start, end, "end");
  afterEdit();
}

function insertPair(open, close) {
  const start = editor.selectionStart;
  const end = editor.selectionEnd;
  const sel = editor.value.substring(start, end);
  editor.setRangeText(open + sel + close, start, end, "end");
  editor.selectionStart = editor.selectionEnd = start + open.length;
  afterEdit();
}

window.addEventListener("keydown", (e) => {
  if (e.key === "F12") {
    e.preventDefault();
    toggleStealth();
    return;
  }

  if (e.isComposing || e.ctrlKey || e.altKey || e.metaKey) return;

  if (e.key === "Enter" && !e.shiftKey && e.target === editor) {
    e.preventDefault();
    insertParagraphBreak();
  }
});

editor.addEventListener("beforeinput", (e) => {
  if (e.inputType !== "insertText" || !e.data || e.data.length !== 1) return;
  const ch = e.data;
  const pos = editor.selectionStart;
  const next = editor.value[pos];

  if (
    (CLOSERS.has(ch) && next === ch) ||
    (ch === '"' && next === "”") ||
    (ch === "'" && next === "’")
  ) {
    e.preventDefault();
    editor.selectionStart = editor.selectionEnd = pos + 1;
    return;
  }
  if (PAIRS[ch]) {
    e.preventDefault();
    insertPair(PAIRS[ch][0], PAIRS[ch][1]);
  }
});

window.addEventListener(
  "wheel",
  (e) => {
    if (!e.ctrlKey) return;
    e.preventDefault();
    const delta = e.deltaY > 0 ? -0.05 : 0.05;
    textAlpha = Math.min(1, Math.max(0.05, textAlpha + delta));
    applyTextAlpha();
    clearTimeout(alphaTimer);
    alphaTimer = setTimeout(() => setSetting("text_alpha", String(textAlpha)), 400);
  },
  { passive: false }
);

editor.addEventListener("input", () => {
  if (handleSmartPunct()) return;
  afterEdit();
});

async function save() {
  if (currentId == null) return;
  if (saving) {
    saveAgain = true;
    return;
  }
  saving = true;
  setSaveState("保存中");
  const id = currentId;
  const content = editor.value;
  const cursor = editor.selectionStart;
  try {
    const res = await invoke("save_chapter", { id, content, cursor });
    todayWords = res.today_words;
    const ch = chapters.find((c) => c.id === id);
    if (ch) ch.words = res.chapter_words;
    if (id === currentId) {
      renderChapters();
      updateWordcount();
    }
    dirty = false;
    setSaveState("已保存");
  } catch (err) {
    console.error("save failed:", err);
    dirty = true;
    setSaveState("保存失败");
  } finally {
    saving = false;
    if (saveAgain) {
      saveAgain = false;
      await save();
    }
  }
}

async function persistCurrent() {
  clearTimeout(saveTimer);
  await save();
}

async function hideToTray(cmd) {
  await persistCurrent();
  try {
    await invoke(cmd);
  } catch (err) {
    console.error(cmd, err);
  }
}

async function loadChapters() {
  try {
    chapters = await invoke("list_chapters");
  } catch (err) {
    console.error("list_chapters failed:", err);
    chapters = [];
  }
  renderChapters();
}

function renderChapters() {
  chapterList.innerHTML = "";
  chapters.forEach((ch) => {
    const li = document.createElement("li");
    li.className = "chapter-item" + (ch.id === currentId ? " active" : "");
    li.dataset.id = ch.id;

    const title = document.createElement("span");
    title.className = "chapter-title";
    title.textContent = ch.title || "未命名";

    const words = document.createElement("span");
    words.className = "chapter-words";
    words.textContent = ch.words;

    const del = document.createElement("button");
    del.className = "chapter-del";
    del.textContent = "×";
    del.title = "删除";

    li.appendChild(title);
    li.appendChild(words);
    li.appendChild(del);

    li.addEventListener("click", () => switchChapter(ch.id));
    del.addEventListener("click", (e) => {
      e.stopPropagation();
      deleteChapter(ch.id, ch.title);
    });
    title.addEventListener("dblclick", (e) => {
      e.stopPropagation();
      startRename(title, ch);
    });

    chapterList.appendChild(li);
  });
}

function startRename(titleEl, ch) {
  titleEl.contentEditable = "true";
  titleEl.focus();
  const range = document.createRange();
  range.selectNodeContents(titleEl);
  const sel = window.getSelection();
  sel.removeAllRanges();
  sel.addRange(range);

  const finish = async (ok) => {
    titleEl.contentEditable = "false";
    titleEl.removeEventListener("blur", onBlur);
    titleEl.removeEventListener("keydown", onKey);
    const next = titleEl.textContent.trim();
    if (!ok || !next || next === ch.title) {
      titleEl.textContent = ch.title || "未命名";
      return;
    }
    try {
      await invoke("rename_chapter", { id: ch.id, title: next });
      await loadChapters();
    } catch (err) {
      console.error("rename_chapter failed:", err);
      titleEl.textContent = ch.title || "未命名";
    }
  };
  const onBlur = () => finish(true);
  const onKey = (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      e.stopPropagation();
      titleEl.blur();
    } else if (e.key === "Escape") {
      e.preventDefault();
      finish(false);
    }
  };
  titleEl.addEventListener("blur", onBlur);
  titleEl.addEventListener("keydown", onKey);
}

async function applyChapter(id) {
  currentId = id;
  try {
    const body = await invoke("load_chapter", { id });
    editor.value = body.content || "";
    const cursor = Math.min(Math.max(0, body.cursor || 0), editor.value.length);
    editor.selectionStart = editor.selectionEnd = cursor;
  } catch (err) {
    console.error("load_chapter failed:", err);
    editor.value = "";
  }
  setSetting("last_chapter_id", String(id));
  renderChapters();
  updateWordcount();
  editor.focus();
}

async function switchChapter(id) {
  if (id === currentId) return;
  await persistCurrent();
  await applyChapter(id);
}

async function createChapter() {
  const title = "第" + (chapters.length + 1) + "章";
  try {
    await persistCurrent();
    const id = await invoke("create_chapter", { title });
    await loadChapters();
    await applyChapter(id);
  } catch (err) {
    console.error("create_chapter failed:", err);
  }
}

async function deleteChapter(id, title) {
  if (!confirm(`删除「${title || "未命名"}」？`)) return;
  try {
    if (id !== currentId) await persistCurrent();
    await invoke("delete_chapter", { id });
  } catch (err) {
    console.error("delete_chapter failed:", err);
    return;
  }
  await loadChapters();
  if (id === currentId) {
    if (chapters.length > 0) {
      await applyChapter(chapters[0].id);
    } else {
      currentId = null;
      editor.value = "";
      updateWordcount();
    }
  }
}

tocBtn.addEventListener("click", () => {
  sidebar.classList.toggle("hidden");
  setSetting("sidebar_hidden", sidebar.classList.contains("hidden") ? "1" : "0");
});

newChapterBtn.addEventListener("click", createChapter);

settingsBtn.addEventListener("click", () => {
  settingsPanel.classList.toggle("hidden");
  if (!settingsPanel.classList.contains("hidden")) {
    loadStats();
  }
});

settingsClose.addEventListener("click", () => {
  settingsPanel.classList.add("hidden");
});

minBtn.addEventListener("click", () => hideToTray("minimize_window"));
closeBtn.addEventListener("click", () => hideToTray("close_window"));

fontSizeInput.addEventListener("input", () => {
  const v = fontSizeInput.value;
  document.documentElement.style.setProperty("--font-size", v + "px");
  fontSizeVal.textContent = v + "px";
  setSetting("font_size", v);
});

lineHeightInput.addEventListener("input", () => {
  const v = lineHeightInput.value;
  document.documentElement.style.setProperty("--line-height", v);
  lineHeightVal.textContent = v;
  setSetting("line_height", v);
});

letterSpacingInput.addEventListener("input", () => {
  const v = letterSpacingInput.value;
  document.documentElement.style.setProperty("--letter-spacing", v + "em");
  letterSpacingVal.textContent = v;
  setSetting("letter_spacing", v);
});

function applyColor(hex) {
  document.documentElement.style.setProperty("--text-color", hexToRgb(hex));
  fontColorInput.value = hex;
  document.querySelectorAll(".swatch:not(.bg)").forEach((s) => {
    s.classList.toggle("active", s.dataset.color === hex);
  });
}

fontColorInput.addEventListener("input", () => {
  applyColor(fontColorInput.value);
  setSetting("font_color", fontColorInput.value);
});

document.querySelectorAll(".swatch:not(.bg)").forEach((s) => {
  s.addEventListener("click", () => {
    applyColor(s.dataset.color);
    setSetting("font_color", s.dataset.color);
  });
});

function applyBg(hex) {
  document.documentElement.style.setProperty("--bg", hex);
  document.querySelectorAll(".swatch.bg").forEach((s) => {
    s.classList.toggle("active", s.dataset.bg === hex);
  });
}

document.querySelectorAll(".swatch.bg").forEach((s) => {
  s.addEventListener("click", () => {
    applyBg(s.dataset.bg);
    setSetting("bg_color", s.dataset.bg);
  });
});

fontFamilySelect.addEventListener("change", () => {
  const v = fontFamilySelect.value;
  document.documentElement.style.setProperty("--font-family", v);
  setSetting("font_family", v);
});

boldBtn.addEventListener("click", () => {
  bold = !bold;
  document.documentElement.style.setProperty("--font-weight", bold ? "700" : "400");
  boldBtn.classList.toggle("active", bold);
  setSetting("font_bold", bold ? "1" : "0");
});

italicBtn.addEventListener("click", () => {
  italic = !italic;
  document.documentElement.style.setProperty("--font-style", italic ? "italic" : "normal");
  italicBtn.classList.toggle("active", italic);
  setSetting("font_italic", italic ? "1" : "0");
});

goalInput.addEventListener("change", () => {
  const g = parseInt(goalInput.value, 10);
  if (!isNaN(g) && g > 0) {
    goal = g;
    invoke("set_goal", { goal: g }).catch((err) => console.error("set_goal:", err));
    updateWordcount();
  }
});

exportBtn.addEventListener("click", async () => {
  await persistCurrent();
  try {
    const path = await invoke("export_txt");
    gitStatus.textContent = "已导出到桌面：" + path;
  } catch (err) {
    console.error("export failed:", err);
    gitStatus.textContent = "导出失败：" + err;
  }
});

async function loadStats() {
  try {
    const stats = await invoke("get_stats", { days: 7 });
    statsList.innerHTML = "";
    if (stats.length === 0) {
      const li = document.createElement("li");
      li.className = "stats-empty";
      li.textContent = "暂无记录，开始写作吧";
      statsList.appendChild(li);
      return;
    }
    stats.forEach((s) => {
      const li = document.createElement("li");
      li.className = "stats-item";
      const d = document.createElement("span");
      d.className = "s-date";
      d.textContent = s.date;
      const w = document.createElement("span");
      w.className = "s-words";
      w.textContent = (s.words >= 0 ? "+" : "") + s.words + " 字";
      li.appendChild(d);
      li.appendChild(w);
      statsList.appendChild(li);
    });
  } catch (err) {
    console.error("get_stats failed:", err);
  }
}

gitSaveBtn.addEventListener("click", async () => {
  const remote = gitRemote.value.trim();
  const token = gitToken.value.trim();
  if (!remote) {
    gitStatus.textContent = "请填写仓库地址";
    return;
  }
  if (!token && !gitHasToken) {
    gitStatus.textContent = "请填写仓库地址和令牌";
    return;
  }
  try {
    await invoke("set_git_config", { remote, token: token || null });
    gitToken.value = "";
    gitHasToken = gitHasToken || Boolean(token);
    if (gitHasToken) gitToken.placeholder = "已配置（留空则不修改）";
    gitStatus.textContent = "配置已保存";
  } catch (err) {
    gitStatus.textContent = "保存失败：" + err;
  }
});

gitSyncBtn.addEventListener("click", async () => {
  await persistCurrent();
  gitStatus.textContent = "同步中…";
  try {
    const msg = await invoke("git_sync");
    gitStatus.textContent = msg;
  } catch (err) {
    gitStatus.textContent = "同步失败：" + err;
  }
});

async function loadGitConfig() {
  try {
    const cfg = await invoke("get_git_config");
    gitRemote.value = cfg.remote || "";
    gitHasToken = Boolean(cfg.has_token);
    if (gitHasToken) {
      gitToken.placeholder = "已配置（留空则不修改）";
    }
  } catch (err) {
    console.error("get_git_config failed:", err);
  }
}

document.addEventListener("visibilitychange", () => {
  if (document.hidden) persistCurrent();
});

window.addEventListener("blur", () => {
  if (dirty) persistCurrent();
});

setInterval(() => {
  if (dirty) persistCurrent();
}, 15000);

listen("hide-requested", () => {
  persistCurrent();
}).catch((err) => console.error("listen hide-requested:", err));

listen("quit-requested", async () => {
  await persistCurrent();
  await invoke("quit_app");
}).catch((err) => console.error("listen quit-requested:", err));

async function init() {
  try {
    goal = await invoke("get_goal");
  } catch (err) {
    console.error("get_goal failed:", err);
  }
  try {
    todayWords = await invoke("get_today_words");
  } catch (err) {
    todayWords = 0;
  }

  await loadChapters();
  const lastId = parseInt(await getSetting("last_chapter_id", "0"), 10);
  const target = chapters.find((c) => c.id === lastId) || chapters[0];
  if (target) {
    await applyChapter(target.id);
  }

  const size = await getSetting("font_size", "18");
  const lh = await getSetting("line_height", "1.9");
  const ls = await getSetting("letter_spacing", "0");
  const color = await getSetting("font_color", "#dcdcdc");
  const bg = await getSetting("bg_color", "#1e1e1e");
  const family = await getSetting("font_family", DEFAULT_FAMILY);
  const b = await getSetting("font_bold", "0");
  const it = await getSetting("font_italic", "0");
  const alpha = parseFloat(await getSetting("text_alpha", "1"));
  const sideHidden = await getSetting("sidebar_hidden", "0");
  const stealthOn = await getSetting("stealth", "0");

  fontSizeInput.value = size;
  fontSizeVal.textContent = size + "px";
  document.documentElement.style.setProperty("--font-size", size + "px");

  lineHeightInput.value = lh;
  lineHeightVal.textContent = lh;
  document.documentElement.style.setProperty("--line-height", lh);

  letterSpacingInput.value = ls;
  letterSpacingVal.textContent = ls;
  document.documentElement.style.setProperty("--letter-spacing", ls + "em");

  applyColor(color);
  applyBg(bg);

  fontFamilySelect.value = family;
  document.documentElement.style.setProperty("--font-family", family);

  bold = b === "1";
  italic = it === "1";
  boldBtn.classList.toggle("active", bold);
  italicBtn.classList.toggle("active", italic);
  document.documentElement.style.setProperty("--font-weight", bold ? "700" : "400");
  document.documentElement.style.setProperty("--font-style", italic ? "italic" : "normal");

  goalInput.value = goal;
  textAlpha = Number.isFinite(alpha) ? Math.min(1, Math.max(0.05, alpha)) : 1;
  applyTextAlpha();

  if (sideHidden === "1") sidebar.classList.add("hidden");
  if (stealthOn === "1") {
    stealth = false;
    await toggleStealth();
  }

  updateWordcount();
  loadGitConfig();
  editor.focus();
}

init();
