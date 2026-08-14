// syswatch 前端逻辑
"use strict";

const app = document.getElementById("app");
const editor = document.getElementById("editor");
const wordcountEl = document.getElementById("wordcount");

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
let stealth = false;
let bold = false;
let italic = false;
let lastCursor = 0;
let saveTimer = null;
let currentId = null;
let chapters = [];

const { invoke } = window.__TAURI__.core;

// ---------- 基础 ----------

function applyTextAlpha() {
  document.documentElement.style.setProperty("--text-alpha", textAlpha.toFixed(2));
}

function countChars(text) {
  return text.replace(/\s+/g, "").length;
}

function updateWordcount() {
  const n = countChars(editor.value);
  const pct = goal > 0 ? Math.round((n / goal) * 100) : 0;
  wordcountEl.textContent = `${n} / ${goal} · ${pct}%`;
}

function hexToRgb(hex) {
  const h = hex.replace("#", "");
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

// 统一编辑后处理：字数 + 光标记录 + 防抖保存
function afterEdit() {
  lastCursor = editor.selectionStart;
  updateWordcount();
  clearTimeout(saveTimer);
  saveTimer = setTimeout(save, 600);
}

function trackCursor() {
  lastCursor = editor.selectionStart;
}

// 智能标点转换：-- → ——，... → ……
function handleSmartPunct() {
  const pos = editor.selectionStart;
  const before = editor.value.slice(0, pos);
  if (before.endsWith("--")) {
    const nb = before.slice(0, -2) + "——";
    editor.value = nb + editor.value.slice(pos);
    editor.selectionStart = editor.selectionEnd = nb.length;
    return true;
  }
  if (before.endsWith("...")) {
    const nb = before.slice(0, -3) + "……";
    editor.value = nb + editor.value.slice(pos);
    editor.selectionStart = editor.selectionEnd = nb.length;
    return true;
  }
  return false;
}

// ---------- F12 背景显隐 + 去边框 ----------

async function toggleStealth() {
  stealth = !stealth;
  app.classList.toggle("stealth", stealth);
  try {
    await invoke("set_window_stealth", { stealth });
  } catch (err) {
    console.error("set_window_stealth failed:", err);
  }
}

// ---------- Enter 分段 / 引号配对 ----------

// 输入字符 -> 插入的 [开符号, 闭符号]（半角引号自动转全角）
const PAIRS = {
  '"': ['“', '”'],
  "'": ['‘', '’'],
  "(": ['(', ')'],
  "[": ['[', ']'],
  "{": ['{', '}'],
  "「": ['「', '」'],
  "“": ['“', '”'],
  "‘": ['‘', '’'],
  "（": ['（', '）'],
  "《": ['《', '》'],
  "【": ['【', '】'],
};
const CLOSERS = new Set(Object.values(PAIRS).map((p) => p[1]));
CLOSERS.add('"');
CLOSERS.add("'");

function insertParagraphBreak() {
  const pos = editor.selectionStart;
  const before = editor.value.slice(0, pos);
  const after = editor.value.slice(editor.selectionEnd);
  // 换行 + 段首自动缩进两个全角空格（网文标准格式）
  const insert = "\n\u3000\u3000";
  editor.value = before + insert + after;
  const np = pos + insert.length;
  editor.selectionStart = editor.selectionEnd = np;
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
  // F12
  if (e.key === "F12") {
    e.preventDefault();
    toggleStealth();
    return;
  }

  if (e.isComposing || e.ctrlKey || e.altKey || e.metaKey) return;

  // Enter 自动分段（Shift+Enter 为普通换行，不拦截）
  if (e.key === "Enter" && !e.shiftKey) {
    e.preventDefault();
    insertParagraphBreak();
  }
});

// 引号/括号配对：用 beforeinput 捕获实际插入字符（含中文输入法产生的全角标点）
editor.addEventListener("beforeinput", (e) => {
  if (e.inputType !== "insertText" || !e.data || e.data.length !== 1) return;
  const ch = e.data;
  const pos = editor.selectionStart;
  const next = editor.value[pos];

  // 闭合跳过：输入闭合符且光标后紧跟该闭合符
  if (
    (CLOSERS.has(ch) && next === ch) ||
    (ch === '"' && next === '”') ||
    (ch === "'" && next === '’')
  ) {
    e.preventDefault();
    editor.selectionStart = editor.selectionEnd = pos + 1;
    return;
  }
  // 自动配对
  if (PAIRS[ch]) {
    e.preventDefault();
    insertPair(PAIRS[ch][0], PAIRS[ch][1]);
  }
});

// ---------- Ctrl+滚轮 文字透明度 ----------

window.addEventListener(
  "wheel",
  (e) => {
    if (!e.ctrlKey) return;
    e.preventDefault();
    const delta = e.deltaY > 0 ? -0.05 : 0.05;
    textAlpha = Math.min(1, Math.max(0.05, textAlpha + delta));
    applyTextAlpha();
  },
  { passive: false }
);

// ---------- 编辑 + 保存 ----------

editor.addEventListener("input", () => {
  if (handleSmartPunct()) return;
  afterEdit();
});
editor.addEventListener("click", trackCursor);
editor.addEventListener("keyup", trackCursor);

async function save() {
  if (currentId == null) return;
  try {
    await invoke("save_chapter", { id: currentId, content: editor.value });
    setSetting("cursor_pos", String(lastCursor));
  } catch (err) {
    console.error("save failed:", err);
  }
}

// ---------- 章节树管理 ----------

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
      deleteChapter(ch.id);
    });
    li.addEventListener("dblclick", () => renameChapter(ch.id, ch.title));

    chapterList.appendChild(li);
  });
}

async function switchChapter(id) {
  if (id === currentId) return;
  await save();
  currentId = id;
  try {
    const content = await invoke("load_chapter", { id });
    editor.value = content;
  } catch (err) {
    console.error("load_chapter failed:", err);
    editor.value = "";
  }
  lastCursor = editor.value.length;
  editor.selectionStart = editor.selectionEnd = lastCursor;
  setSetting("last_chapter_id", String(id));
  renderChapters();
  updateWordcount();
  editor.focus();
}

async function createChapter() {
  const title = "第" + (chapters.length + 1) + "章";
  try {
    const id = await invoke("create_chapter", { title });
    await loadChapters();
    await switchChapter(id);
  } catch (err) {
    console.error("create_chapter failed:", err);
  }
}

async function deleteChapter(id) {
  if (!confirm("删除该章节？")) return;
  try {
    await invoke("delete_chapter", { id });
  } catch (err) {
    console.error("delete_chapter failed:", err);
    return;
  }
  await loadChapters();
  if (id === currentId) {
    if (chapters.length > 0) {
      await switchChapter(chapters[0].id);
    } else {
      currentId = null;
      editor.value = "";
      updateWordcount();
    }
  }
}

async function renameChapter(id, oldTitle) {
  const title = prompt("章节标题", oldTitle);
  if (title == null || title.trim() === "") return;
  try {
    await invoke("rename_chapter", { id, title: title.trim() });
    await loadChapters();
  } catch (err) {
    console.error("rename_chapter failed:", err);
  }
}

tocBtn.addEventListener("click", () => {
  sidebar.classList.toggle("hidden");
});

newChapterBtn.addEventListener("click", createChapter);

// ---------- 设置面板开关 ----------

settingsBtn.addEventListener("click", () => {
  settingsPanel.classList.toggle("hidden");
  if (!settingsPanel.classList.contains("hidden")) {
    loadStats();
  }
});

settingsClose.addEventListener("click", () => {
  settingsPanel.classList.add("hidden");
});

// ---------- 窗口控制 ----------

minBtn.addEventListener("click", () => {
  invoke("minimize_window").catch((err) => console.error("minimize:", err));
});

closeBtn.addEventListener("click", () => {
  invoke("close_window").catch((err) => console.error("close:", err));
});

// ---------- 字号 / 行距 / 字距 ----------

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

// ---------- 颜色 ----------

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

// ---------- 背景色 ----------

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

// ---------- 字体 / 样式 ----------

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

// ---------- 目标 ----------

goalInput.addEventListener("change", () => {
  const g = parseInt(goalInput.value, 10);
  if (!isNaN(g) && g > 0) {
    goal = g;
    invoke("set_goal", { goal: g }).catch((err) => console.error("set_goal:", err));
    updateWordcount();
  }
});

// ---------- 导出 ----------

exportBtn.addEventListener("click", async () => {
  try {
    const path = await invoke("export_txt");
    alert("已导出到：\n" + path);
  } catch (err) {
    console.error("export failed:", err);
    alert("导出失败：" + err);
  }
});

// ---------- 统计 ----------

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
      w.textContent = s.words + " 字";
      li.appendChild(d);
      li.appendChild(w);
      statsList.appendChild(li);
    });
  } catch (err) {
    console.error("get_stats failed:", err);
  }
}

// ---------- Git 同步 ----------

gitSaveBtn.addEventListener("click", async () => {
  const remote = gitRemote.value.trim();
  const token = gitToken.value.trim();
  if (!remote || !token) {
    gitStatus.textContent = "请填写仓库地址和令牌";
    return;
  }
  try {
    await invoke("set_git_config", { remote, token });
    gitToken.value = "";
    gitStatus.textContent = "配置已保存";
  } catch (err) {
    gitStatus.textContent = "保存失败：" + err;
  }
});

gitSyncBtn.addEventListener("click", async () => {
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
    if (cfg.has_token) {
      gitToken.placeholder = "已配置（留空则不修改）";
    }
  } catch (err) {
    console.error("get_git_config failed:", err);
  }
}

// ---------- 启动 ----------

async function init() {
  try {
    goal = await invoke("get_goal");
  } catch (err) {
    console.error("get_goal failed:", err);
  }

  // 加载章节列表并恢复上次编辑的章节
  await loadChapters();
  const lastId = parseInt(await getSetting("last_chapter_id", "0"), 10);
  const target = chapters.find((c) => c.id === lastId) || chapters[0];
  if (target) {
    currentId = target.id;
    try {
      editor.value = await invoke("load_chapter", { id: currentId });
    } catch (err) {
      console.error("load_chapter failed:", err);
      editor.value = "";
    }
  }

  const size = await getSetting("font_size", "18");
  const lh = await getSetting("line_height", "1.9");
  const ls = await getSetting("letter_spacing", "0");
  const color = await getSetting("font_color", "#dcdcdc");
  const bg = await getSetting("bg_color", "#1e1e1e");
  const family = await getSetting("font_family", DEFAULT_FAMILY);
  const b = await getSetting("font_bold", "0");
  const it = await getSetting("font_italic", "0");
  const cursorPos = parseInt(await getSetting("cursor_pos", "0"), 10);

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

  // 断点续写：恢复到上次光标位置
  const clamped = Math.min(cursorPos || 0, editor.value.length);
  editor.selectionStart = editor.selectionEnd = clamped;

  applyTextAlpha();
  updateWordcount();
  loadGitConfig();
  editor.focus();
}

init();
