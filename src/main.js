import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import "./styles.css";

const app = document.querySelector("#app");

app.innerHTML = `
  <main class="shell">
    <section class="toolbar">
      <div>
        <h1>copy-tool</h1>
        <p class="subtitle">把本地文本模拟键盘输入到 RDP 或堡垒机窗口</p>
      </div>
      <div class="actions">
        <input id="file-input" type="file" accept=".txt,text/plain" hidden />
        <button id="import-btn" type="button">导入 .txt</button>
        <button id="start-btn" class="primary" type="button">开始输入</button>
        <button id="stop-btn" type="button" disabled>停止</button>
      </div>
    </section>

    <section class="editor-wrap">
      <textarea id="text-input" spellcheck="false" placeholder="把要输入到远程桌面的文本粘贴到这里，或导入 .txt 文件。"></textarea>
    </section>

    <section class="settings">
      <label>
        <span>开始倒计时</span>
        <input id="start-delay" type="number" min="1" max="30" value="5" />
        <small>秒</small>
      </label>
      <label>
        <span>字符间隔</span>
        <input id="char-delay" type="number" min="0" max="1000" value="25" />
        <small>毫秒</small>
      </label>
      <label>
        <span>换行间隔</span>
        <input id="line-delay" type="number" min="0" max="3000" value="120" />
        <small>毫秒</small>
      </label>
    </section>

    <section class="status-panel">
      <div>
        <strong id="status-title">就绪</strong>
        <p id="status-detail">粘贴文本后点击“开始输入”，倒计时期间切换到 RDP 输入框。</p>
      </div>
      <div class="metrics">
        <span id="char-count">0 字符</span>
        <span id="progress">0 / 0</span>
      </div>
    </section>

    <section class="permission" id="permission"></section>

  </main>
`;

const els = {
  text: document.querySelector("#text-input"),
  file: document.querySelector("#file-input"),
  importBtn: document.querySelector("#import-btn"),
  startBtn: document.querySelector("#start-btn"),
  stopBtn: document.querySelector("#stop-btn"),
  startDelay: document.querySelector("#start-delay"),
  charDelay: document.querySelector("#char-delay"),
  lineDelay: document.querySelector("#line-delay"),
  statusTitle: document.querySelector("#status-title"),
  statusDetail: document.querySelector("#status-detail"),
  charCount: document.querySelector("#char-count"),
  progress: document.querySelector("#progress"),
  permission: document.querySelector("#permission")
};

let running = false;
const supportedCharacterPattern = /^[\t\n\r -~]*$/u;

function setRunning(value) {
  running = value;
  els.startBtn.disabled = value;
  els.importBtn.disabled = value;
  els.stopBtn.disabled = !value;
  els.stopBtn.textContent = "停止";
}

function updateTextStats() {
  const count = Array.from(els.text.value).length;
  els.charCount.textContent = `${count} 字符`;
}

function setStatus(title, detail, kind = "neutral") {
  els.statusTitle.textContent = title;
  els.statusDetail.textContent = detail;
  els.statusTitle.dataset.kind = kind;
}

function resetToReady(
  detail = "粘贴文本后点击“开始输入”，倒计时期间切换到 RDP 输入框。",
  title = "就绪",
  kind = "success"
) {
  setRunning(false);
  els.progress.textContent = "0 / 0";
  setStatus(title, detail, kind);
  els.text.focus();
}

function readNumber(input, fallback) {
  const value = Number(input.value);
  return Number.isFinite(value) ? value : fallback;
}

async function startTyping(text) {
  setRunning(true);
  els.progress.textContent = `0 / ${Array.from(text).length}`;
  setStatus("准备输入", "倒计时开始后，请切换到 RDP 或堡垒机目标输入框。");

  try {
    await invoke("start_typing", {
      request: {
        text,
        startDelaySeconds: Math.max(1, Math.min(30, readNumber(els.startDelay, 5))),
        charDelayMs: Math.max(0, Math.min(1000, readNumber(els.charDelay, 25))),
        lineDelayMs: Math.max(0, Math.min(3000, readNumber(els.lineDelay, 120)))
      }
    });
  } catch (error) {
    resetToReady(String(error), "启动失败", "error");
  }
}

function findUnsupportedCharacters(text) {
  const unsupported = [];
  const seen = new Set();

  for (const ch of text) {
    if (!supportedCharacterPattern.test(ch) && !seen.has(ch)) {
      seen.add(ch);
      unsupported.push(ch);
    }
  }

  return unsupported;
}

function describeUnsupportedCharacters(chars) {
  return chars
    .slice(0, 12)
    .map((ch) => {
      if (ch === "\t") return "Tab";
      if (ch === "\n") return "换行";
      if (ch === "\r") return "回车";
      return ch;
    })
    .join(" ");
}

els.text.addEventListener("input", updateTextStats);

els.importBtn.addEventListener("click", () => {
  els.file.click();
});

els.file.addEventListener("change", async () => {
  const file = els.file.files?.[0];
  if (!file) return;
  try {
    const text = await file.text();
    els.text.value = text.replace(/^\uFEFF/, "").replace(/\r\n/g, "\n").replace(/\r/g, "\n");
    updateTextStats();
    setStatus("已导入", `${file.name} 已载入编辑框。`);
  } catch (error) {
    setStatus("导入失败", String(error), "error");
  } finally {
    els.file.value = "";
  }
});

els.startBtn.addEventListener("click", async () => {
  const text = els.text.value;
  if (!text.trim()) {
    setStatus("没有可输入内容", "请先粘贴文本或导入 .txt 文件。", "error");
    return;
  }

  const unsupported = findUnsupportedCharacters(text);
  if (unsupported.length > 0) {
    const suffix = unsupported.length > 12 ? ` 等 ${unsupported.length} 种` : "";
    setStatus(
      "包含不支持字符",
      `只能输入英文、数字、标准 ASCII 符号、Tab 和换行。不支持：${describeUnsupportedCharacters(unsupported)}${suffix}`,
      "error"
    );
    els.text.focus();
    return;
  }

  await startTyping(text);
});

els.stopBtn.addEventListener("click", async () => {
  setRunning(false);
  setStatus("已停止", "已强制停止，可以继续编辑后再次开始。", "success");
  els.text.focus();

  try {
    await invoke("stop_typing");
  } catch (error) {
    setStatus("停止失败", String(error), "error");
  }
});

listen("typing://status", (event) => {
  const payload = event.payload;
  switch (payload.kind) {
    case "countdown":
      setRunning(true);
      setStatus("倒计时", `${payload.remaining_seconds} 秒后开始输入。请切换到目标输入框。`);
      break;
    case "started":
      setRunning(true);
      setStatus("输入中", "正在模拟键盘输入。需要中断时，请回到本窗口点击停止。Windows 版本也可尝试按 ESC。");
      break;
    case "progress":
      els.progress.textContent = `${payload.done} / ${payload.total}`;
      if (payload.total > 0 && payload.done >= payload.total) {
        setTimeout(() => {
          if (running) {
            resetToReady(`已输入 ${payload.total} 个字符，可以继续编辑后再次开始。`);
          }
        }, 50);
      }
      break;
    case "stopped":
      resetToReady(payload.message ?? "输入已中断，可以继续编辑后再次开始。", "就绪");
      break;
    case "error":
      resetToReady(payload.message, "输入失败", "error");
      break;
  }
});

invoke("permission_hint")
  .then((hint) => {
    els.permission.textContent = hint;
  })
  .catch(() => {
    els.permission.textContent = "";
  });

updateTextStats();
