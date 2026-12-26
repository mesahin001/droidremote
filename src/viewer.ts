import "./styles.css";
import {
  adbForceStopApp,
  adbGetDeviceInfo,
  adbInputKeyevent,
  adbInputSwipe,
  adbInputTap,
  adbInputText,
  adbInstallApkBytes,
  adbLaunchApp,
  adbListApps,
  adbSaveScreenshot,
  adbShellExec,
  adbUninstallApp,
  closeViewerWindow,
  getSessionDevice,
  scrcpyInput,
  scrcpyStart,
  scrcpyStop,
  toggleViewerFullscreen,
} from "./api";
import { canDecodeH264, ScrcpyPlayer } from "./scrcpy";
import type { AppEntry, ControlMessage, DeviceConfig, DeviceInfo, StreamQuality } from "./types";

type TabId = "remote" | "device" | "apps" | "shell";

const params = new URLSearchParams(window.location.search);
const sessionId = params.get("session") ?? "";
const streamPort = params.get("streamPort") ?? "";
const token = params.get("token") ?? "";
const ffmpegAvailable = params.get("ffmpeg") === "1";

const lang = (localStorage.getItem("droidremote_lang") === "en" ? "en" : "tr") as "tr" | "en";

const V_I18N = {
  tr: {
    screenshot: "Ekran Görüntüsü",
    savingShot: "Kaydediliyor...",
    refreshSnap: "Yenile",
    sidebar: "Panel",
    fullscreen: "Tam Ekran",
    disconnect: "Kapat",
    tabRemote: "Kumanda",
    tabDevice: "Cihaz",
    tabApps: "Uygulama",
    tabShell: "ADB Shell",
    hintStream: "Tıkla: Dokun · Sürükle: Kaydır · Ok Tuşları: D-Pad · Enter: OK · Esc: Geri",
    sendTextPh: "TV'ye metin gönder...",
    sendTextBtn: "Gönder",
    refreshInfo: "Bilgileri Yenile",
    wake: "Uyandır",
    sleep: "Uyku",
    reboot: "Yeniden Başlat",
    rebootConfirm: "Cihazı yeniden başlatmak istediğinize emin misiniz?",
    searchApps: "Paket ara...",
    systemApps: "Sistem uygulamalarını göster",
    installApk: "APK Yükle",
    installingApk: "Yükleniyor...",
    launch: "Aç",
    stop: "Durdur",
    uninstall: "Kaldır",
    uninstallConfirm: (pkg: string) => `${pkg} uygulamasını kaldırmak istiyor musunuz?`,
    shellPh: "ADB shell komutu (ör. getprop ro.product.model)",
    shellRun: "Çalıştır",
    shotSaved: (path: string) => `Ekran görüntüsü kaydedildi: ${path}`,
    errAction: (e: string) => `İşlem hatası: ${e}`,
    liveFallback: (e: string) => `Hızlı görüntü açılamadı, eski yönteme geçildi: ${e}`,
    streamEnded: "akış kapandı",
    loading: "Yükleniyor...",
    noApps: "Uygulama bulunamadı.",
    modeNoFfmpeg: "ffmpeg yok — Snapshot akışı aktif",
  },
  en: {
    screenshot: "Screenshot",
    savingShot: "Saving...",
    refreshSnap: "Refresh",
    sidebar: "Panel",
    fullscreen: "Fullscreen",
    disconnect: "Disconnect",
    tabRemote: "Remote",
    tabDevice: "Device",
    tabApps: "Apps",
    tabShell: "ADB Shell",
    hintStream: "Click: Tap · Drag: Swipe · Arrows: D-Pad · Enter: OK · Esc: Back",
    sendTextPh: "Send text to device...",
    sendTextBtn: "Send",
    refreshInfo: "Refresh Info",
    wake: "Wake",
    sleep: "Sleep",
    reboot: "Reboot",
    rebootConfirm: "Are you sure you want to reboot this device?",
    searchApps: "Filter packages...",
    systemApps: "Show system apps",
    installApk: "Install APK",
    installingApk: "Installing...",
    launch: "Launch",
    stop: "Stop",
    uninstall: "Uninstall",
    uninstallConfirm: (pkg: string) => `Uninstall ${pkg}?`,
    shellPh: "ADB shell command (e.g. getprop ro.product.model)",
    shellRun: "Run",
    shotSaved: (path: string) => `Screenshot saved: ${path}`,
    errAction: (e: string) => `Action failed: ${e}`,
    liveFallback: (e: string) => `Fast video failed, using the old method: ${e}`,
    streamEnded: "stream closed",
    loading: "Loading...",
    noApps: "No packages found.",
    modeNoFfmpeg: "ffmpeg unavailable — Snapshot stream active",
  },
} as const;

const vt = V_I18N[lang];

let device: DeviceConfig | null = null;
let deviceInfo: DeviceInfo | null = null;
let activeTab: TabId = "remote";
let sidebarOpen = true;
let currentQuality: StreamQuality = "720p";
let apps: AppEntry[] = [];
let includeSystemApps = false;
let appFilter = "";
let loadingApps = false;
let installingApk = false;
let shellOutput = "";
let savingShot = false;
let streamBust = Date.now();
let toasts: { id: number; message: string; kind: "info" | "success" | "error" }[] = [];
let toastSeq = 0;

function escapeHtml(raw: string): string {
  return raw
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

function showToast(message: string, kind: "info" | "success" | "error" = "info") {
  const id = ++toastSeq;
  toasts.push({ id, message, kind });
  renderToasts();
  setTimeout(() => {
    toasts = toasts.filter((t) => t.id !== id);
    renderToasts();
  }, 3600);
}

function renderToasts() {
  const el = document.getElementById("viewer-toasts");
  if (!el) return;
  el.innerHTML = toasts
    .map((t) => `<div class="toast toast-${t.kind}">${escapeHtml(t.message)}</div>`)
    .join("");
}

function buildMediaUrl(): string {
  if (!streamPort || !token || !sessionId) return "";
  if (currentQuality === "snapshot") {
    return `http://127.0.0.1:${streamPort}/snapshot.png?token=${token}&session=${sessionId}&t=${streamBust}`;
  }
  return `http://127.0.0.1:${streamPort}/stream.mjpeg?token=${token}&session=${sessionId}&quality=${currentQuality}&t=${streamBust}`;
}

function mapPointerToDevice(
  img: HTMLElement,
  clientX: number,
  clientY: number
): { x: number; y: number } {
  const rect = img.getBoundingClientRect();
  const devW = deviceInfo?.width || 3840;
  const devH = deviceInfo?.height || 2160;
  const nx = Math.max(0, Math.min(1, (clientX - rect.left) / Math.max(1, rect.width)));
  const ny = Math.max(0, Math.min(1, (clientY - rect.top) / Math.max(1, rect.height)));
  return {
    x: Math.round(nx * devW),
    y: Math.round(ny * devH),
  };
}

async function refreshDeviceInfo() {
  if (!device) return;
  try {
    deviceInfo = await adbGetDeviceInfo(device.host, device.port);
    renderSidebarBody();
    const meta = document.getElementById("viewer-meta");
    if (meta && deviceInfo) {
      meta.textContent = `${device.host}:${device.port} · ${deviceInfo.model} · Android ${deviceInfo.android_version} · ${deviceInfo.width}x${deviceInfo.height}`;
    }
  } catch (err) {
    showToast(vt.errAction(String(err)), "error");
  }
}

async function loadAppList() {
  if (!device) return;
  loadingApps = true;
  renderSidebarBody();
  try {
    apps = await adbListApps(device.host, device.port, includeSystemApps);
  } catch (err) {
    showToast(vt.errAction(String(err)), "error");
  } finally {
    loadingApps = false;
    renderSidebarBody();
  }
}

async function takeScreenshot() {
  if (!device || savingShot) return;
  savingShot = true;
  updateToolbarButtons();
  try {
    const savedPath = await adbSaveScreenshot(device.host, device.port, device.name);
    showToast(vt.shotSaved(savedPath), "success");
  } catch (err) {
    showToast(vt.errAction(String(err)), "error");
  } finally {
    savingShot = false;
    updateToolbarButtons();
  }
}

function updateToolbarButtons() {
  const shotBtn = document.getElementById("btn-screenshot") as HTMLButtonElement | null;
  if (shotBtn) {
    shotBtn.disabled = savingShot;
    shotBtn.textContent = savingShot ? vt.savingShot : vt.screenshot;
  }
  const snapBtn = document.getElementById("btn-refresh-snap");
  if (snapBtn) {
    snapBtn.classList.toggle("hidden", currentQuality !== "snapshot");
  }
}

// Low-latency stream state. `player` is set only while scrcpy video is shown.
let player: ScrcpyPlayer | null = null;
let streamRun = 0;
let h264Supported = false;

function showSurface(live: boolean) {
  document.getElementById("screen-canvas")?.classList.toggle("hidden", !live);
  document.getElementById("screen-img")?.classList.toggle("hidden", live);
}

function showFallback() {
  player?.close();
  player = null;
  streamBust = Date.now();
  const img = document.getElementById("screen-img") as HTMLImageElement | null;
  if (img) img.src = buildMediaUrl();
  showSurface(false);
}

async function startLive() {
  const run = ++streamRun;
  const canvas = document.getElementById("screen-canvas") as HTMLCanvasElement | null;
  const img = document.getElementById("screen-img") as HTMLImageElement | null;
  player?.close();
  player = null;
  if (!canvas || !h264Supported || currentQuality === "snapshot") {
    await scrcpyStop(sessionId).catch(() => {});
    if (run === streamRun) showFallback();
    return;
  }

  // Stop the old MJPEG stream before the new one starts.
  img?.removeAttribute("src");
  showSurface(true);
  const startedAt = Date.now();
  const failed = (reason: string) => {
    if (run !== streamRun) return;
    streamRun++;
    void scrcpyStop(sessionId).catch(() => {});
    showToast(vt.liveFallback(reason), "error");
    showFallback();
  };
  const next = new ScrcpyPlayer(canvas, () => void scrcpyInput(sessionId, { type: "resetVideo" }), failed);
  player = next;
  try {
    await scrcpyStart(sessionId, currentQuality, (packet) => {
      if (run !== streamRun) return;
      if (packet) {
        next.push(packet);
      } else if (Date.now() - startedAt > 10_000) {
        void startLive(); // It worked before, so reconnect.
      } else {
        failed(vt.streamEnded);
      }
    });
  } catch (err) {
    failed(String(err));
  }
}

function reloadStream() {
  void startLive();
  updateToolbarButtons();
}

/** Sends input over the open scrcpy connection, or runs `fallback` when there is none. */
async function sendInput(message: ControlMessage, fallback: () => Promise<unknown>) {
  try {
    if (player && (await scrcpyInput(sessionId, message))) return;
    await fallback();
  } catch (err) {
    showToast(vt.errAction(String(err)), "error");
  }
}

function sendKey(keycode: number) {
  if (!device) return;
  const { host, port } = device;
  void sendInput({ type: "key", keycode }, () => adbInputKeyevent(host, port, keycode));
}

function sendText(text: string): Promise<void> {
  if (!device) return Promise.resolve();
  const { host, port } = device;
  return sendInput({ type: "text", text }, () => adbInputText(host, port, text));
}

function renderSidebarBody() {
  const body = document.getElementById("sidebar-content");
  if (!body || !device) return;

  if (activeTab === "remote") {
    body.innerHTML = `
      <div class="dpad-grid">
        <div></div>
        <button class="dpad-btn" data-key="19" title="Up">&#x25B2;</button>
        <div></div>
        <button class="dpad-btn" data-key="21" title="Left">&#x25C0;</button>
        <button class="dpad-btn dpad-ok" data-key="23" title="OK">OK</button>
        <button class="dpad-btn" data-key="22" title="Right">&#x25B6;</button>
        <div></div>
        <button class="dpad-btn" data-key="20" title="Down">&#x25BC;</button>
        <div></div>
      </div>

      <div class="remote-row">
        <button class="remote-mini-btn" data-key="4">Back</button>
        <button class="remote-mini-btn" data-key="3">Home</button>
        <button class="remote-mini-btn" data-key="82">Menu</button>
        <button class="remote-mini-btn" data-key="187">Apps</button>
      </div>

      <div class="remote-row">
        <button class="remote-mini-btn" data-key="25">Vol -</button>
        <button class="remote-mini-btn" data-key="164">Mute</button>
        <button class="remote-mini-btn" data-key="24">Vol +</button>
        <button class="remote-mini-btn danger" data-key="26">Power</button>
      </div>

      <div class="remote-row">
        <button class="remote-mini-btn" data-key="88">Prev</button>
        <button class="remote-mini-btn" data-key="85">Play/Pause</button>
        <button class="remote-mini-btn" data-key="87">Next</button>
        <button class="remote-mini-btn" data-key="176">Settings</button>
      </div>

      <form id="text-send-form" style="display:flex; gap:8px; margin-top:4px;">
        <input class="form-input" id="remote-text-input" type="text" placeholder="${escapeHtml(vt.sendTextPh)}" />
        <button class="btn btn-primary btn-sm" type="submit">${vt.sendTextBtn}</button>
      </form>
    `;

    body.querySelectorAll<HTMLButtonElement>("[data-key]").forEach((btn) => {
      btn.addEventListener("click", () => {
        sendKey(Number(btn.dataset.key));
      });
    });

    document.getElementById("text-send-form")?.addEventListener("submit", (e) => {
      e.preventDefault();
      if (!device) return;
      const input = document.getElementById("remote-text-input") as HTMLInputElement | null;
      const val = input?.value ?? "";
      if (!val) return;
      void sendText(val).then(() => {
        if (input) input.value = "";
      });
    });
    return;
  }

  if (activeTab === "device") {
    const info = deviceInfo;
    body.innerHTML = `
      <div style="display:flex; gap:8px; flex-wrap:wrap;">
        <button class="btn btn-secondary btn-sm" id="btn-refresh-info">${vt.refreshInfo}</button>
        <button class="btn btn-secondary btn-sm" data-key="224">${vt.wake}</button>
        <button class="btn btn-secondary btn-sm" data-key="223">${vt.sleep}</button>
        <button class="btn btn-danger btn-sm" id="btn-reboot">${vt.reboot}</button>
      </div>
      ${
        info
          ? `
        <div class="info-list">
          <div class="info-row"><span class="info-key">Model</span><span class="info-val">${escapeHtml(info.manufacturer)} ${escapeHtml(info.model)} (${escapeHtml(info.device)})</span></div>
          <div class="info-row"><span class="info-key">Android</span><span class="info-val">${escapeHtml(info.android_version)} (SDK ${escapeHtml(info.sdk_version)})</span></div>
          <div class="info-row"><span class="info-key">Resolution</span><span class="info-val">${info.width}x${info.height}</span></div>
          <div class="info-row"><span class="info-key">IP</span><span class="info-val">${escapeHtml(info.ip_address)}</span></div>
          <div class="info-row"><span class="info-key">Storage</span><span class="info-val">${escapeHtml(info.storage_summary)}</span></div>
          <div class="info-row"><span class="info-key">Memory</span><span class="info-val">${escapeHtml(info.memory_summary)}</span></div>
          <div class="info-row"><span class="info-key">Foreground</span><span class="info-val">${escapeHtml(info.foreground_app)}</span></div>
          <div class="info-row"><span class="info-key">Uptime</span><span class="info-val">${escapeHtml(info.uptime)}</span></div>
          <div class="info-row"><span class="info-key">Build</span><span class="info-val">${escapeHtml(info.build_id)}</span></div>
        </div>
      `
          : `<div class="form-hint">${vt.loading}</div>`
      }
    `;

    document.getElementById("btn-refresh-info")?.addEventListener("click", () => void refreshDeviceInfo());
    body.querySelectorAll<HTMLButtonElement>("[data-key]").forEach((btn) => {
      btn.addEventListener("click", () => {
        sendKey(Number(btn.dataset.key));
      });
    });
    document.getElementById("btn-reboot")?.addEventListener("click", () => {
      if (!device || !window.confirm(vt.rebootConfirm)) return;
      void adbShellExec(device.host, device.port, "reboot")
        .then(() => showToast("Rebooting...", "info"))
        .catch((e) => showToast(vt.errAction(String(e)), "error"));
    });
    return;
  }

  if (activeTab === "apps") {
    const filtered = apps.filter((a) =>
      a.package_name.toLowerCase().includes(appFilter.toLowerCase())
    );
    body.innerHTML = `
      <div style="display:flex; gap:8px; align-items:center;">
        <input class="form-input" id="app-search" type="text" placeholder="${escapeHtml(vt.searchApps)}" value="${escapeHtml(appFilter)}" />
        <label class="btn btn-primary btn-sm" style="white-space:nowrap;">
          ${installingApk ? vt.installingApk : vt.installApk}
          <input id="apk-file-input" type="file" accept=".apk" class="hidden" ${installingApk ? "disabled" : ""} />
        </label>
      </div>
      <label class="checkbox-row">
        <input id="chk-sys-apps" type="checkbox" ${includeSystemApps ? "checked" : ""} />
        <span>${vt.systemApps}</span>
      </label>
      ${
        loadingApps
          ? `<div class="form-hint">${vt.loading}</div>`
          : filtered.length === 0
            ? `<div class="form-hint">${vt.noApps}</div>`
            : `<div class="apps-list">
              ${filtered
                .slice(0, 120)
                .map(
                  (a) => `
                  <div class="app-item">
                    <div class="app-pkg">${escapeHtml(a.package_name)}</div>
                    <div class="app-actions">
                      <button class="btn btn-secondary btn-sm" data-app-op="launch" data-pkg="${escapeHtml(a.package_name)}">${vt.launch}</button>
                      <button class="btn btn-secondary btn-sm" data-app-op="stop" data-pkg="${escapeHtml(a.package_name)}">${vt.stop}</button>
                      <button class="btn btn-ghost btn-sm btn-ghost-danger" data-app-op="uninstall" data-pkg="${escapeHtml(a.package_name)}">${vt.uninstall}</button>
                    </div>
                  </div>
                `
                )
                .join("")}
            </div>`
      }
    `;

    document.getElementById("app-search")?.addEventListener("input", (e) => {
      appFilter = (e.target as HTMLInputElement).value;
      renderSidebarBody();
      const el = document.getElementById("app-search") as HTMLInputElement | null;
      if (el) {
        el.focus();
        el.setSelectionRange(el.value.length, el.value.length);
      }
    });

    document.getElementById("chk-sys-apps")?.addEventListener("change", (e) => {
      includeSystemApps = (e.target as HTMLInputElement).checked;
      void loadAppList();
    });

    document.getElementById("apk-file-input")?.addEventListener("change", async (e) => {
      const file = (e.target as HTMLInputElement).files?.[0];
      if (!file || !device) return;
      installingApk = true;
      renderSidebarBody();
      try {
        const buf = await file.arrayBuffer();
        const bytes = Array.from(new Uint8Array(buf));
        const res = await adbInstallApkBytes(device.host, device.port, bytes);
        showToast(res.trim() || "APK installed", "success");
        void loadAppList();
      } catch (err) {
        showToast(vt.errAction(String(err)), "error");
      } finally {
        installingApk = false;
        renderSidebarBody();
      }
    });

    body.querySelectorAll<HTMLButtonElement>("[data-app-op]").forEach((btn) => {
      btn.addEventListener("click", async () => {
        if (!device) return;
        const op = btn.dataset.appOp;
        const pkg = btn.dataset.pkg ?? "";
        try {
          if (op === "launch") {
            await adbLaunchApp(device.host, device.port, pkg);
            showToast(`Launched ${pkg}`, "success");
          } else if (op === "stop") {
            await adbForceStopApp(device.host, device.port, pkg);
            showToast(`Stopped ${pkg}`, "info");
          } else if (op === "uninstall") {
            if (!window.confirm(vt.uninstallConfirm(pkg))) return;
            const res = await adbUninstallApp(device.host, device.port, pkg);
            showToast(res.trim() || `Uninstalled ${pkg}`, "info");
            void loadAppList();
          }
        } catch (err) {
          showToast(vt.errAction(String(err)), "error");
        }
      });
    });
    return;
  }

  if (activeTab === "shell") {
    body.innerHTML = `
      <form id="shell-form" style="display:flex; gap:8px;">
        <input class="form-input" id="shell-cmd-input" type="text" placeholder="${escapeHtml(vt.shellPh)}" />
        <button class="btn btn-primary btn-sm" type="submit">${vt.shellRun}</button>
      </form>
      <div class="quick-chips">
        <button class="chip-btn" data-chip="wm size">wm size</button>
        <button class="chip-btn" data-chip="ip addr show">ip addr</button>
        <button class="chip-btn" data-chip="dumpsys battery">battery</button>
        <button class="chip-btn" data-chip="ps -A | head -n 20">ps</button>
        <button class="chip-btn" data-chip="logcat -d -t 30">logcat</button>
      </div>
      <pre class="shell-output" id="shell-out">${escapeHtml(shellOutput || "$ _")}</pre>
    `;

    const runShell = async (cmd: string) => {
      if (!device || !cmd.trim()) return;
      shellOutput = `$ ${cmd}\n...`;
      const outEl = document.getElementById("shell-out");
      if (outEl) outEl.textContent = shellOutput;
      try {
        const res = await adbShellExec(device.host, device.port, cmd);
        shellOutput = `$ ${cmd}\n${res || "(empty)"}`;
      } catch (err) {
        shellOutput = `$ ${cmd}\nError: ${String(err)}`;
      }
      const nextOut = document.getElementById("shell-out");
      if (nextOut) nextOut.textContent = shellOutput;
    };

    document.getElementById("shell-form")?.addEventListener("submit", (e) => {
      e.preventDefault();
      const input = document.getElementById("shell-cmd-input") as HTMLInputElement | null;
      if (input?.value) void runShell(input.value);
    });

    body.querySelectorAll<HTMLButtonElement>("[data-chip]").forEach((btn) => {
      btn.addEventListener("click", () => {
        const cmd = btn.dataset.chip ?? "";
        const input = document.getElementById("shell-cmd-input") as HTMLInputElement | null;
        if (input) input.value = cmd;
        void runShell(cmd);
      });
    });
  }
}

function renderViewer() {
  const root = document.getElementById("viewer-app");
  if (!root || !device) return;

  root.innerHTML = `
    <div class="viewer-layout">
      <header class="viewer-toolbar">
        <div class="viewer-title-group">
          <span class="viewer-device-name">${escapeHtml(device.name)}</span>
          <span class="viewer-device-meta" id="viewer-meta">${escapeHtml(device.host)}:${device.port}${!ffmpegAvailable && !h264Supported ? ` · ${vt.modeNoFfmpeg}` : ""}</span>
        </div>
        <div class="viewer-toolbar-actions">
          <select class="form-select viewer-select" id="sel-quality">
            <option value="720p" ${currentQuality === "720p" ? "selected" : ""}>720p Live</option>
            <option value="1080p" ${currentQuality === "1080p" ? "selected" : ""}>1080p Live</option>
            <option value="480p" ${currentQuality === "480p" ? "selected" : ""}>480p Live</option>
            <option value="snapshot" ${currentQuality === "snapshot" ? "selected" : ""}>Snapshot</option>
          </select>
          <button class="btn btn-secondary btn-sm ${currentQuality === "snapshot" ? "" : "hidden"}" id="btn-refresh-snap">${vt.refreshSnap}</button>
          <button class="btn btn-primary btn-sm" id="btn-screenshot">${vt.screenshot}</button>
          <button class="btn btn-secondary btn-sm" id="btn-toggle-sidebar">${vt.sidebar}</button>
          <button class="btn btn-secondary btn-sm" id="btn-fullscreen">${vt.fullscreen}</button>
          <button class="btn btn-danger btn-sm" id="btn-disconnect">${vt.disconnect}</button>
        </div>
      </header>

      <div class="viewer-main">
        <div class="screen-stage" id="screen-stage" tabindex="0">
          <img class="screen-img hidden" id="screen-img" alt="Android Screen" draggable="false" />
          <canvas class="screen-img hidden" id="screen-canvas"></canvas>
          <div class="screen-overlay-hint">${vt.hintStream}</div>
        </div>

        <aside class="viewer-sidebar ${sidebarOpen ? "" : "hidden"}" id="viewer-sidebar">
          <div class="sidebar-tabs">
            <button class="sidebar-tab ${activeTab === "remote" ? "active" : ""}" data-tab="remote">${vt.tabRemote}</button>
            <button class="sidebar-tab ${activeTab === "device" ? "active" : ""}" data-tab="device">${vt.tabDevice}</button>
            <button class="sidebar-tab ${activeTab === "apps" ? "active" : ""}" data-tab="apps">${vt.tabApps}</button>
            <button class="sidebar-tab ${activeTab === "shell" ? "active" : ""}" data-tab="shell">${vt.tabShell}</button>
          </div>
          <div class="sidebar-content" id="sidebar-content"></div>
        </aside>
      </div>
    </div>
    <div id="viewer-toasts" class="toast-stack"></div>
  `;

  bindViewerEvents();
  renderSidebarBody();
  renderToasts();
}

function bindViewerEvents() {
  document.getElementById("sel-quality")?.addEventListener("change", (e) => {
    currentQuality = (e.target as HTMLSelectElement).value as StreamQuality;
    reloadStream();
  });

  document.getElementById("btn-refresh-snap")?.addEventListener("click", () => reloadStream());
  document.getElementById("btn-screenshot")?.addEventListener("click", () => void takeScreenshot());
  document.getElementById("btn-toggle-sidebar")?.addEventListener("click", () => {
    sidebarOpen = !sidebarOpen;
    document.getElementById("viewer-sidebar")?.classList.toggle("hidden", !sidebarOpen);
  });
  document.getElementById("btn-fullscreen")?.addEventListener("click", () => {
    void toggleViewerFullscreen();
  });
  document.getElementById("btn-disconnect")?.addEventListener("click", () => {
    void closeViewerWindow();
  });

  document.querySelectorAll<HTMLButtonElement>(".sidebar-tab").forEach((btn) => {
    btn.addEventListener("click", () => {
      activeTab = btn.dataset.tab as TabId;
      document.querySelectorAll(".sidebar-tab").forEach((b) => b.classList.remove("active"));
      btn.classList.add("active");
      if (activeTab === "apps" && apps.length === 0) {
        void loadAppList();
      } else {
        renderSidebarBody();
      }
    });
  });

  const img = document.getElementById("screen-img") as HTMLImageElement | null;
  let downPos: { clientX: number; clientY: number; x: number; y: number; time: number } | null = null;

  img?.addEventListener("pointerdown", (e) => {
    if (e.button !== 0 || !img) return;
    document.getElementById("screen-stage")?.focus();
    const pt = mapPointerToDevice(img, e.clientX, e.clientY);
    downPos = { clientX: e.clientX, clientY: e.clientY, x: pt.x, y: pt.y, time: Date.now() };
  });

  img?.addEventListener("pointerup", (e) => {
    if (!downPos || !img || !device) return;
    const up = mapPointerToDevice(img, e.clientX, e.clientY);
    const dist = Math.hypot(e.clientX - downPos.clientX, e.clientY - downPos.clientY);
    if (dist < 10) {
      void adbInputTap(device.host, device.port, up.x, up.y).catch((err) =>
        showToast(vt.errAction(String(err)), "error")
      );
    } else {
      const dur = Math.max(120, Math.min(1200, Date.now() - downPos.time));
      void adbInputSwipe(device.host, device.port, downPos.x, downPos.y, up.x, up.y, dur).catch(
        (err) => showToast(vt.errAction(String(err)), "error")
      );
    }
    downPos = null;
  });

  img?.addEventListener(
    "wheel",
    (e) => {
      if (!device || !img) return;
      e.preventDefault();
      const pt = mapPointerToDevice(img, e.clientX, e.clientY);
      const dy = e.deltaY > 0 ? -320 : 320;
      const devH = deviceInfo?.height || 2160;
      const y2 = Math.max(0, Math.min(devH, pt.y + dy));
      void adbInputSwipe(device.host, device.port, pt.x, pt.y, pt.x, y2, 180);
    },
    { passive: false }
  );

  const canvas = document.getElementById("screen-canvas") as HTMLCanvasElement | null;
  if (canvas) bindLiveTouch(canvas);

  const stage = document.getElementById("screen-stage");
  stage?.addEventListener("keydown", (e) => {
    if (!device) return;
    if (e.ctrlKey && e.shiftKey && e.code === "KeyF") {
      e.preventDefault();
      void toggleViewerFullscreen();
      return;
    }
    if (e.ctrlKey && e.shiftKey && e.code === "KeyD") {
      e.preventDefault();
      void closeViewerWindow();
      return;
    }

    const keyMap: Record<string, number> = {
      ArrowUp: 19,
      ArrowDown: 20,
      ArrowLeft: 21,
      ArrowRight: 22,
      Enter: 23,
      Escape: 4,
      Backspace: 67,
      Home: 3,
      PageUp: 24,
      PageDown: 25,
    };

    if (keyMap[e.key] !== undefined) {
      e.preventDefault();
      sendKey(keyMap[e.key]);
    } else if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) {
      e.preventDefault();
      void sendText(e.key);
    }
  });
}

/** Sends real touch events, so dragging follows the finger. */
function bindLiveTouch(canvas: HTMLCanvasElement) {
  let pressed = false;
  let pendingMove: PointerEvent | null = null;

  const position = (e: MouseEvent) => {
    if (!player?.width || !player.height) return null;
    const { width, height } = player;
    const rect = canvas.getBoundingClientRect();
    const scale = (value: number, size: number, max: number) =>
      Math.max(0, Math.min(max - 1, Math.round((value / Math.max(1, size)) * max)));
    return {
      x: scale(e.clientX - rect.left, rect.width, width),
      y: scale(e.clientY - rect.top, rect.height, height),
      width,
      height,
    };
  };
  const touch = (action: 0 | 1 | 2, e: PointerEvent) => {
    const pos = position(e);
    if (pos) void sendInput({ type: "touch", action, ...pos }, async () => {});
  };
  const flushMove = () => {
    if (pendingMove && pressed) touch(2, pendingMove);
    pendingMove = null;
  };

  canvas.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    document.getElementById("screen-stage")?.focus();
    canvas.setPointerCapture(e.pointerId);
    pressed = true;
    touch(0, e);
  });
  canvas.addEventListener("pointermove", (e) => {
    if (!pressed) return;
    // At most one move per displayed frame.
    if (!pendingMove) requestAnimationFrame(flushMove);
    pendingMove = e;
  });
  const release = (e: PointerEvent) => {
    if (!pressed) return;
    flushMove();
    pressed = false;
    touch(1, e);
  };
  canvas.addEventListener("pointerup", release);
  canvas.addEventListener("pointercancel", release);
  canvas.addEventListener(
    "wheel",
    (e) => {
      e.preventDefault();
      const pos = position(e);
      if (pos) void sendInput({ type: "scroll", ...pos, amount: e.deltaY > 0 ? -1 : 1 }, async () => {});
    },
    { passive: false }
  );
}

async function initViewer() {
  try {
    device = await getSessionDevice(sessionId);
    currentQuality = device.stream_quality;
    h264Supported = await canDecodeH264();
    renderViewer();
    void startLive();
    void refreshDeviceInfo();
  } catch (err) {
    const root = document.getElementById("viewer-app");
    if (root) {
      root.innerHTML = `<div class="app-shell"><div class="form-error">${escapeHtml(String(err))}</div></div>`;
    }
  }
}

void initViewer();
