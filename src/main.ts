import "./styles.css";
import {
  checkDeviceOnline,
  discoverDevices,
  loadDevices,
  openDeviceSession,
  saveDevices,
  sendWol,
} from "./api";
import type {
  DeviceConfig,
  DeviceRuntimeState,
  DiscoveredDevice,
  StreamQuality,
} from "./types";

type Lang = "tr" | "en";

interface ToastItem {
  id: number;
  message: string;
  kind: "info" | "success" | "error";
}

const I18N = {
  tr: {
    subtitle: "ADB üzerinden canlı ekran, ekran görüntüsü ve Android TV cihaz yöneticisi",
    scanAll: "Tümünü Tara",
    addDevice: "Cihaz Ekle",
    shortcutFullscreen: "Tam ekranı aç/kapat",
    shortcutDisconnect: "Bağlantıyı kapat ve launcher'a dön",
    shortcutTap: "Ekrana tıkla / sürükle (dokunma ve kaydırma)",
    savedCount: (n: number) => `${n} kayıtlı cihaz`,
    onlineMs: (ms: number, model?: string | null) =>
      model ? `Çevrimiçi · ${ms} ms · ${model}` : `Çevrimiçi · ${ms} ms`,
    offline: "Çevrimdışı",
    checking: "Kontrol...",
    waiting: "Beklemede",
    fullscreenBadge: "Tam Ekran",
    connect: "Bağlan",
    opening: "Açılıyor...",
    checkStatusTitle: "ADB durumunu kontrol et",
    wakeTitle: (mac: string) => `Wake-on-LAN (${mac})`,
    wakeNoMacTitle: "Wake-on-LAN için MAC adresi tanımlı değil",
    editTitle: "Cihazı düzenle",
    deleteTitle: "Cihazı sil",
    emptyTitle: "Henüz kayıtlı Android cihaz yok",
    emptyDesc:
      "USB/Ağ hata ayıklaması açık Android TV Box, telefon veya tabletinizi IP adresi (ör. 192.168.1.50:5555) ile ekleyin ya da aşağıdaki ağ taramasından tek tıkla bağlanın.",
    emptyCta: "+ İlk Cihazı Ekle",
    modalEdit: "Cihazı Düzenle",
    modalAdd: "Yeni Android Cihaz Ekle",
    fieldName: "Cihaz Adı",
    fieldNamePh: "Örn. Salon TV Box",
    fieldHost: "IP Adresi / Host",
    fieldHostPh: "192.168.1.50 veya 192.168.1.50:5555",
    fieldHostHint:
      "İpucu: IP:Port (ör. 192.168.1.50:5555) yapıştırdığınızda port alanı otomatik doldurulur.",
    fieldPort: "ADB Portu",
    fieldQuality: "Varsayılan Akış Kalitesi",
    fieldMac: "MAC Adresi (Opsiyonel)",
    fieldMacPh: "AA:BB:CC:DD:EE:FF (Wake-on-LAN için)",
    fieldFullscreen: "Doğrudan tam ekran pencere ile başlat",
    cancel: "İptal",
    update: "Güncelle",
    save: "Kaydet",
    errName: "Cihaz adı boş bırakılamaz.",
    errHost: "Host veya IP adresi boş bırakılamaz.",
    errPort: "Port 1 ile 65535 arasında geçerli bir sayı olmalıdır.",
    errSave: (e: string) => `Kaydedilemedi: ${e}`,
    errConnect: (e: string) => `Bağlantı açılamadı: ${e}`,
    errWol: (e: string) => `Wake-on-LAN hatası: ${e}`,
    errLoad: (e: string) => `Cihaz listesi yüklenemedi: ${e}`,
    errDelete: (e: string) => `Cihaz silinemedi: ${e}`,
    toastWol: (name: string, mac: string) => `${name} için Magic Packet gönderildi (${mac})`,
    toastUpdated: "Cihaz güncellendi.",
    toastAdded: "Yeni cihaz eklendi.",
    toastDeleted: "Cihaz silindi.",
    deleteModalTitle: "Cihazı Sil",
    deleteModalMsg: (name: string, ep: string) =>
      `"${name}" (${ep}) kaydını silmek istediğinize emin misiniz?`,
    deleteCancel: "Vazgeç",
    deleteConfirm: "Sil",
    discoveredTitle: "Ağdaki Aktif ADB Cihazları",
    discoveredSubtitle: "Yerel ağ (port 5555) ve Tailscale üzerinden otomatik bulunur",
    discoveredScanning: "Ağ taranıyor...",
    discoveredEmpty: "Yerel ağda port 5555 açık Android cihaz bulunamadı.",
    discoverAction: "Ağı Tara",
    discoveredSave: "Kaydet",
    discoveredSaved: "Kayıtlı",
    discoveredSourceLan: "LAN · ADB",
    discoveredSourceTailscale: "Tailscale · ADB",
    toastSavedFromDiscovery: (name: string) => `${name} kayıtlı cihazlara eklendi.`,
    errDiscover: (e: string) => `Ağ taraması başarısız: ${e}`,
  },
  en: {
    subtitle: "Live screen control, screenshots, and Android TV management over ADB",
    scanAll: "Scan All",
    addDevice: "Add Device",
    shortcutFullscreen: "Toggle fullscreen",
    shortcutDisconnect: "Disconnect & return to launcher",
    shortcutTap: "Click / drag screen to tap or swipe",
    savedCount: (n: number) => `${n} saved ${n === 1 ? "device" : "devices"}`,
    onlineMs: (ms: number, model?: string | null) =>
      model ? `Online · ${ms} ms · ${model}` : `Online · ${ms} ms`,
    offline: "Offline",
    checking: "Checking...",
    waiting: "Idle",
    fullscreenBadge: "Fullscreen",
    connect: "Connect",
    opening: "Opening...",
    checkStatusTitle: "Check ADB status",
    wakeTitle: (mac: string) => `Wake-on-LAN (${mac})`,
    wakeNoMacTitle: "No MAC address configured for Wake-on-LAN",
    editTitle: "Edit device",
    deleteTitle: "Delete device",
    emptyTitle: "No Android devices saved yet",
    emptyDesc:
      "Add your Android TV Box, phone, or tablet by IP (e.g. 192.168.1.50:5555) or connect directly from LAN discovery below.",
    emptyCta: "+ Add Your First Device",
    modalEdit: "Edit Device",
    modalAdd: "Add New Android Device",
    fieldName: "Display Name",
    fieldNamePh: "e.g. Living Room TV Box",
    fieldHost: "IP Address / Host",
    fieldHostPh: "192.168.1.50 or 192.168.1.50:5555",
    fieldHostHint:
      "Tip: Pasting IP:Port (e.g. 192.168.1.50:5555) auto-fills the port field.",
    fieldPort: "ADB Port",
    fieldQuality: "Default Stream Quality",
    fieldMac: "MAC Address (Optional)",
    fieldMacPh: "AA:BB:CC:DD:EE:FF (for Wake-on-LAN)",
    fieldFullscreen: "Launch directly in fullscreen",
    cancel: "Cancel",
    update: "Update",
    save: "Save",
    errName: "Display name is required.",
    errHost: "Host or IP address is required.",
    errPort: "Port must be a valid integer between 1 and 65535.",
    errSave: (e: string) => `Failed to save: ${e}`,
    errConnect: (e: string) => `Could not open session: ${e}`,
    errWol: (e: string) => `Wake-on-LAN failed: ${e}`,
    errLoad: (e: string) => `Failed to load devices: ${e}`,
    errDelete: (e: string) => `Failed to delete device: ${e}`,
    toastWol: (name: string, mac: string) => `Magic Packet sent to ${name} (${mac})`,
    toastUpdated: "Device updated.",
    toastAdded: "Device added.",
    toastDeleted: "Device deleted.",
    deleteModalTitle: "Delete Device",
    deleteModalMsg: (name: string, ep: string) =>
      `Are you sure you want to delete "${name}" (${ep})?`,
    deleteCancel: "Keep",
    deleteConfirm: "Delete",
    discoveredTitle: "Active ADB Devices on Network",
    discoveredSubtitle: "Auto-discovered on LAN (port 5555) & Tailscale",
    discoveredScanning: "Scanning network...",
    discoveredEmpty: "No active ADB devices (port 5555) found on your LAN.",
    discoverAction: "Scan Network",
    discoveredSave: "Save",
    discoveredSaved: "Saved",
    discoveredSourceLan: "LAN · ADB",
    discoveredSourceTailscale: "Tailscale · ADB",
    toastSavedFromDiscovery: (name: string) => `${name} added to saved devices.`,
    errDiscover: (e: string) => `Network discovery failed: ${e}`,
  },
} as const;

let currentLang: Lang = (() => {
  const saved = localStorage.getItem("droidremote_lang");
  if (saved === "en" || saved === "tr") return saved;
  return "tr";
})();

function t() {
  return I18N[currentLang];
}

let devices: DeviceConfig[] = [];
const runtimeState = new Map<string, DeviceRuntimeState>();
let discoveredDevices: DiscoveredDevice[] = [];
let discovering = false;
let editingId: string | null = null;
let deletingId: string | null = null;
let connectingId: string | null = null;
let modalError = "";
let toasts: ToastItem[] = [];
let toastSeq = 0;

function escapeHtml(raw: string): string {
  return raw
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

function showToast(message: string, kind: ToastItem["kind"] = "info") {
  const id = ++toastSeq;
  toasts.push({ id, message, kind });
  renderToasts();
  setTimeout(() => {
    toasts = toasts.filter((item) => item.id !== id);
    renderToasts();
  }, 3400);
}

function renderToasts() {
  const container = document.getElementById("toast-stack");
  if (!container) return;
  container.innerHTML = toasts
    .map((item) => `<div class="toast toast-${item.kind}">${escapeHtml(item.message)}</div>`)
    .join("");
}

function setLang(lang: Lang) {
  currentLang = lang;
  localStorage.setItem("droidremote_lang", lang);
  render();
}

async function refreshStatus(device: DeviceConfig) {
  runtimeState.set(device.id, {
    checking: true,
    status: runtimeState.get(device.id)?.status ?? null,
  });
  render();
  try {
    const status = await checkDeviceOnline(device.host, device.port);
    runtimeState.set(device.id, { checking: false, status });
  } catch (err) {
    runtimeState.set(device.id, {
      checking: false,
      status: { online: false, latency_ms: null, model: null, error: String(err) },
    });
  }
  render();
}

async function refreshAllStatuses() {
  await Promise.all(devices.map((d) => refreshStatus(d)));
}

async function runDiscovery(silent = false) {
  if (discovering) return;
  discovering = true;
  render();
  try {
    discoveredDevices = await discoverDevices();
  } catch (err) {
    if (!silent) {
      showToast(t().errDiscover(String(err)), "error");
    }
  } finally {
    discovering = false;
    render();
  }
}

function isDeviceSaved(d: DiscoveredDevice): boolean {
  return devices.some(
    (saved) => saved.host.toLowerCase() === d.host.toLowerCase() && saved.port === d.port
  );
}

function toConfigFromDiscovered(d: DiscoveredDevice): DeviceConfig {
  return {
    id: `disc-${d.host}-${d.port}`,
    name: d.name,
    host: d.host,
    port: d.port,
    mac_address: null,
    start_fullscreen: false,
    stream_quality: "720p",
  };
}

async function saveFromDiscovery(index: number) {
  const item = discoveredDevices[index];
  if (!item || isDeviceSaved(item)) return;
  const newDev: DeviceConfig = {
    ...toConfigFromDiscovered(item),
    id: crypto.randomUUID(),
  };
  try {
    devices = await saveDevices([...devices, newDev]);
    showToast(t().toastSavedFromDiscovery(newDev.name), "success");
    render();
    void refreshStatus(newDev);
  } catch (err) {
    showToast(t().errSave(String(err)), "error");
  }
}

async function connectDirect(device: DeviceConfig) {
  if (connectingId) return;
  connectingId = device.id;
  render();
  try {
    await openDeviceSession(device);
  } catch (err) {
    showToast(t().errConnect(String(err)), "error");
  } finally {
    connectingId = null;
    render();
  }
}

function openAddModal(prefill?: Partial<DeviceConfig>) {
  editingId = "__new__";
  modalError = "";
  render();
  if (prefill) {
    const nameEl = document.getElementById("f-name") as HTMLInputElement | null;
    const hostEl = document.getElementById("f-host") as HTMLInputElement | null;
    const portEl = document.getElementById("f-port") as HTMLInputElement | null;
    if (nameEl && prefill.name) nameEl.value = prefill.name;
    if (hostEl && prefill.host) hostEl.value = prefill.host;
    if (portEl && prefill.port) portEl.value = String(prefill.port);
  }
  setTimeout(() => document.getElementById("f-name")?.focus(), 20);
}

function openEditModal(id: string) {
  editingId = id;
  modalError = "";
  render();
  setTimeout(() => document.getElementById("f-name")?.focus(), 20);
}

function closeModal() {
  editingId = null;
  modalError = "";
  render();
}

function parseEndpointInput(raw: string): { host: string; port?: number } {
  let cleaned = raw.trim().replace(/^adb:\/\//i, "");
  if (!cleaned.startsWith("[") && cleaned.split(":").length === 2) {
    const [h, p] = cleaned.split(":");
    const parsedPort = Number.parseInt(p, 10);
    if (Number.isInteger(parsedPort) && parsedPort >= 1 && parsedPort <= 65535) {
      return { host: h.trim(), port: parsedPort };
    }
  }
  return { host: cleaned };
}

async function handleModalSubmit(e: Event) {
  e.preventDefault();
  const tr = t();
  const name = (document.getElementById("f-name") as HTMLInputElement).value.trim();
  const hostInput = (document.getElementById("f-host") as HTMLInputElement).value.trim();
  const portVal = Number((document.getElementById("f-port") as HTMLInputElement).value.trim());
  const quality = (document.getElementById("f-quality") as HTMLSelectElement).value as StreamQuality;
  const mac = (document.getElementById("f-mac") as HTMLInputElement).value.trim();
  const fullscreen = (document.getElementById("f-fullscreen") as HTMLInputElement).checked;

  if (!name) {
    modalError = tr.errName;
    renderModalError();
    return;
  }
  if (!hostInput) {
    modalError = tr.errHost;
    renderModalError();
    return;
  }
  const parsed = parseEndpointInput(hostInput);
  const effectivePort = parsed.port ?? portVal;
  if (!Number.isInteger(effectivePort) || effectivePort < 1 || effectivePort > 65535) {
    modalError = tr.errPort;
    renderModalError();
    return;
  }

  const isEdit = editingId && editingId !== "__new__";
  const nextDevice: DeviceConfig = {
    id: isEdit ? editingId! : crypto.randomUUID(),
    name,
    host: parsed.host,
    port: effectivePort,
    mac_address: mac || null,
    start_fullscreen: fullscreen,
    stream_quality: quality,
  };

  const nextList = isEdit
    ? devices.map((d) => (d.id === editingId ? nextDevice : d))
    : [...devices, nextDevice];

  try {
    devices = await saveDevices(nextList);
    editingId = null;
    modalError = "";
    showToast(isEdit ? tr.toastUpdated : tr.toastAdded, "success");
    render();
    void refreshStatus(nextDevice);
  } catch (err) {
    modalError = tr.errSave(String(err));
    renderModalError();
  }
}

function renderModalError() {
  const errEl = document.getElementById("modal-error");
  if (!errEl) return;
  errEl.textContent = modalError;
  errEl.classList.toggle("hidden", !modalError);
}

async function handleWol(device: DeviceConfig) {
  if (!device.mac_address) return;
  try {
    await sendWol(device.mac_address);
    showToast(t().toastWol(device.name, device.mac_address), "success");
  } catch (err) {
    showToast(t().errWol(String(err)), "error");
  }
}

async function confirmDelete() {
  if (!deletingId) return;
  const nextList = devices.filter((d) => d.id !== deletingId);
  try {
    devices = await saveDevices(nextList);
    runtimeState.delete(deletingId);
    deletingId = null;
    showToast(t().toastDeleted, "info");
    render();
  } catch (err) {
    showToast(t().errDelete(String(err)), "error");
  }
}

function renderStatusPill(device: DeviceConfig): string {
  const tr = t();
  const state = runtimeState.get(device.id);
  if (state?.checking) {
    return `<span class="status-pill status-checking"><span class="status-dot"></span>${tr.checking}</span>`;
  }
  if (state?.status?.online) {
    const ms = state.status.latency_ms ?? 0;
    return `<span class="status-pill status-online"><span class="status-dot"></span>${escapeHtml(tr.onlineMs(ms, state.status.model))}</span>`;
  }
  if (state?.status && !state.status.online) {
    return `<span class="status-pill status-offline" title="${escapeHtml(state.status.error ?? "")}"><span class="status-dot"></span>${tr.offline}</span>`;
  }
  return `<span class="status-pill status-idle"><span class="status-dot"></span>${tr.waiting}</span>`;
}

function renderDeviceCard(device: DeviceConfig): string {
  const tr = t();
  const isConnecting = connectingId === device.id;
  return `
    <article class="host-card">
      <div class="card-header">
        ${renderStatusPill(device)}
        <div class="card-badges">
          <span class="meta-badge">${escapeHtml(device.stream_quality)}</span>
          ${device.start_fullscreen ? `<span class="meta-badge">${tr.fullscreenBadge}</span>` : ""}
        </div>
      </div>

      <div class="card-body">
        <h3 class="host-name" title="${escapeHtml(device.name)}">${escapeHtml(device.name)}</h3>
        <div class="host-endpoint">${escapeHtml(device.host)}:${device.port}</div>
        ${device.mac_address ? `<div class="host-mac">MAC: ${escapeHtml(device.mac_address)}</div>` : ""}
      </div>

      <div class="card-actions">
        <button class="btn btn-primary btn-connect" data-action="connect" data-id="${escapeHtml(device.id)}" ${isConnecting ? "disabled" : ""}>
          ${isConnecting ? tr.opening : tr.connect}
        </button>
        <button class="btn btn-ghost" data-action="check" data-id="${escapeHtml(device.id)}" title="${escapeHtml(tr.checkStatusTitle)}">
          &#x21BB;
        </button>
        <button class="btn btn-ghost" data-action="wol" data-id="${escapeHtml(device.id)}" ${device.mac_address ? "" : "disabled"} title="${escapeHtml(device.mac_address ? tr.wakeTitle(device.mac_address) : tr.wakeNoMacTitle)}">
          &#x23FB;
        </button>
        <button class="btn btn-ghost" data-action="edit" data-id="${escapeHtml(device.id)}" title="${escapeHtml(tr.editTitle)}">
          &#x270E;
        </button>
        <button class="btn btn-ghost btn-ghost-danger" data-action="delete" data-id="${escapeHtml(device.id)}" title="${escapeHtml(tr.deleteTitle)}">
          &#x2715;
        </button>
      </div>
    </article>
  `;
}

function renderDiscoveredSection(): string {
  const tr = t();
  const cards = discoveredDevices
    .map((item, idx) => {
      const saved = isDeviceSaved(item);
      const sourceLabel =
        item.source === "tailscale" ? tr.discoveredSourceTailscale : tr.discoveredSourceLan;
      const isConnecting = connectingId === `disc-${item.host}-${item.port}`;
      return `
        <article class="discovered-card">
          <div class="card-header">
            <span class="source-badge">${escapeHtml(sourceLabel)}</span>
            ${item.latency_ms !== null ? `<span class="meta-badge">${item.latency_ms} ms</span>` : ""}
          </div>
          <div class="card-body">
            <h3 class="host-name">${escapeHtml(item.name)}</h3>
            <div class="host-endpoint">${escapeHtml(item.host)}:${item.port}</div>
            ${item.device ? `<div class="host-mac">${escapeHtml(item.device)}</div>` : ""}
          </div>
          <div class="card-actions">
            <button class="btn btn-primary btn-connect" data-action="connect-discovered" data-idx="${idx}" ${isConnecting ? "disabled" : ""}>
              ${isConnecting ? tr.opening : tr.connect}
            </button>
            <button class="btn btn-secondary" data-action="save-discovered" data-idx="${idx}" ${saved ? "disabled" : ""}>
              ${saved ? tr.discoveredSaved : tr.discoveredSave}
            </button>
          </div>
        </article>
      `;
    })
    .join("");

  return `
    <section class="discovered-section">
      <div class="section-header">
        <div class="section-title-wrap">
          <h2 class="section-title">${tr.discoveredTitle}</h2>
          <span class="section-subtitle">${tr.discoveredSubtitle}</span>
        </div>
        <button class="btn btn-secondary" id="btn-discover" ${discovering ? "disabled" : ""}>
          ${discovering ? tr.discoveredScanning : tr.discoverAction}
        </button>
      </div>
      ${
        discoveredDevices.length > 0
          ? `<div class="discovered-grid">${cards}</div>`
          : `<div class="discovered-empty">${discovering ? tr.discoveredScanning : tr.discoveredEmpty}</div>`
      }
    </section>
  `;
}

function renderFormModal(): string {
  if (!editingId) return "";
  const tr = t();
  const isEdit = editingId !== "__new__";
  const current = isEdit ? devices.find((d) => d.id === editingId) : undefined;

  return `
    <div class="modal-backdrop" id="modal-backdrop">
      <div class="modal-panel" role="dialog" aria-modal="true">
        <div class="modal-header">
          <h2 class="modal-title">${isEdit ? tr.modalEdit : tr.modalAdd}</h2>
          <button class="btn btn-ghost" id="btn-close-modal" type="button">&#x2715;</button>
        </div>

        <form id="device-form" class="modal-form">
          <div class="modal-body">
            <div class="form-grid">
              <div class="form-field full">
                <label class="form-label" for="f-name">${tr.fieldName}</label>
                <input class="form-input" id="f-name" type="text" placeholder="${escapeHtml(tr.fieldNamePh)}" value="${escapeHtml(current?.name ?? "")}" required />
              </div>

              <div class="form-field full">
                <label class="form-label" for="f-host">${tr.fieldHost}</label>
                <input class="form-input" id="f-host" type="text" placeholder="${escapeHtml(tr.fieldHostPh)}" value="${escapeHtml(current?.host ?? "")}" required />
                <div class="form-hint">${tr.fieldHostHint}</div>
              </div>

              <div class="form-field">
                <label class="form-label" for="f-port">${tr.fieldPort}</label>
                <input class="form-input" id="f-port" type="number" min="1" max="65535" value="${current?.port ?? 5555}" required />
              </div>

              <div class="form-field">
                <label class="form-label" for="f-quality">${tr.fieldQuality}</label>
                <select class="form-select" id="f-quality">
                  <option value="720p" ${(current?.stream_quality ?? "720p") === "720p" ? "selected" : ""}>720p Live (Fast)</option>
                  <option value="1080p" ${current?.stream_quality === "1080p" ? "selected" : ""}>1080p Live (HD)</option>
                  <option value="480p" ${current?.stream_quality === "480p" ? "selected" : ""}>480p Live (Low Bandwidth)</option>
                  <option value="snapshot" ${current?.stream_quality === "snapshot" ? "selected" : ""}>Snapshot Mode</option>
                </select>
              </div>

              <div class="form-field full">
                <label class="form-label" for="f-mac">${tr.fieldMac}</label>
                <input class="form-input" id="f-mac" type="text" placeholder="${escapeHtml(tr.fieldMacPh)}" value="${escapeHtml(current?.mac_address ?? "")}" />
              </div>

              <div class="form-field full">
                <label class="checkbox-row">
                  <input id="f-fullscreen" type="checkbox" ${current?.start_fullscreen ? "checked" : ""} />
                  <span>${tr.fieldFullscreen}</span>
                </label>
              </div>

              <div id="modal-error" class="form-error full ${modalError ? "" : "hidden"}">${escapeHtml(modalError)}</div>
            </div>
          </div>

          <div class="modal-footer">
            <button type="button" class="btn btn-secondary" id="btn-cancel-modal">${tr.cancel}</button>
            <button type="submit" class="btn btn-primary">${isEdit ? tr.update : tr.save}</button>
          </div>
        </form>
      </div>
    </div>
  `;
}

function renderDeleteModal(): string {
  if (!deletingId) return "";
  const tr = t();
  const target = devices.find((d) => d.id === deletingId);
  if (!target) return "";

  return `
    <div class="modal-backdrop" id="delete-backdrop">
      <div class="modal-panel" role="dialog" aria-modal="true" style="max-width: 420px">
        <div class="modal-header">
          <h2 class="modal-title">${tr.deleteModalTitle}</h2>
          <button class="btn btn-ghost" id="btn-cancel-delete" type="button">&#x2715;</button>
        </div>
        <p style="margin: 0 0 18px; color: var(--text-secondary); line-height: 1.5; font-size: 0.92rem;">
          ${escapeHtml(tr.deleteModalMsg(target.name, `${target.host}:${target.port}`))}
        </p>
        <div class="modal-footer">
          <button type="button" class="btn btn-secondary" id="btn-keep-device">${tr.deleteCancel}</button>
          <button type="button" class="btn btn-danger" id="btn-confirm-delete">${tr.deleteConfirm}</button>
        </div>
      </div>
    </div>
  `;
}

function render() {
  const tr = t();
  const root = document.getElementById("app");
  if (!root) return;

  root.innerHTML = `
    <div class="app-shell">
      <header class="topbar">
        <div class="brand">
          <div class="brand-icon" aria-hidden="true">
            <svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
              <rect x="2" y="4" width="20" height="14" rx="2.5"></rect>
              <circle cx="12" cy="11" r="2.5"></circle>
              <path d="M8 21h8M12 18v3"></path>
            </svg>
          </div>
          <div>
            <h1 class="brand-title">DroidRemote</h1>
            <p class="brand-subtitle">${tr.subtitle}</p>
          </div>
        </div>

        <div class="topbar-actions">
          <div class="lang-switch" role="group" aria-label="Language">
            <button class="lang-btn ${currentLang === "tr" ? "active" : ""}" data-lang="tr">TR</button>
            <button class="lang-btn ${currentLang === "en" ? "active" : ""}" data-lang="en">EN</button>
          </div>
          ${
            devices.length > 0
              ? `<button class="btn btn-secondary" id="btn-refresh-all">${tr.scanAll}</button>`
              : ""
          }
          <button class="btn btn-primary" id="btn-add-device">+ ${tr.addDevice}</button>
        </div>
      </header>

      <div class="shortcut-bar">
        <div class="shortcut-items">
          <span class="shortcut-item"><kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>F</kbd> ${tr.shortcutFullscreen}</span>
          <span class="shortcut-item"><kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>D</kbd> ${tr.shortcutDisconnect}</span>
          <span class="shortcut-item"><kbd>Click / Drag</kbd> ${tr.shortcutTap}</span>
        </div>
        <span>${tr.savedCount(devices.length)}</span>
      </div>

      ${
        devices.length === 0
          ? `
        <section class="empty-state">
          <h2>${tr.emptyTitle}</h2>
          <p>${tr.emptyDesc}</p>
          <button class="btn btn-primary" id="btn-empty-add">${tr.emptyCta}</button>
        </section>
      `
          : `<section class="host-grid">${devices.map(renderDeviceCard).join("")}</section>`
      }

      ${renderDiscoveredSection()}
    </div>

    ${renderFormModal()}
    ${renderDeleteModal()}
    <div id="toast-stack" class="toast-stack"></div>
  `;

  bindEvents();
  renderToasts();
}

function bindEvents() {
  document.querySelectorAll<HTMLButtonElement>("[data-lang]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const lang = btn.dataset.lang;
      if (lang === "en" || lang === "tr") setLang(lang);
    });
  });

  document.getElementById("btn-add-device")?.addEventListener("click", () => openAddModal());
  document.getElementById("btn-empty-add")?.addEventListener("click", () => openAddModal());
  document.getElementById("btn-refresh-all")?.addEventListener("click", () => void refreshAllStatuses());
  document.getElementById("btn-discover")?.addEventListener("click", () => void runDiscovery(false));

  document.querySelectorAll<HTMLButtonElement>("[data-action]").forEach((btn) => {
    btn.addEventListener("click", () => {
      const action = btn.dataset.action;
      const id = btn.dataset.id;
      const idx = btn.dataset.idx !== undefined ? Number(btn.dataset.idx) : -1;

      if (action === "connect-discovered" && idx >= 0 && discoveredDevices[idx]) {
        void connectDirect(toConfigFromDiscovered(discoveredDevices[idx]));
        return;
      }
      if (action === "save-discovered" && idx >= 0) {
        void saveFromDiscovery(idx);
        return;
      }

      const device = devices.find((d) => d.id === id);
      if (!device) return;

      if (action === "connect") void connectDirect(device);
      else if (action === "check") void refreshStatus(device);
      else if (action === "wol") void handleWol(device);
      else if (action === "edit") openEditModal(device.id);
      else if (action === "delete") {
        deletingId = device.id;
        render();
      }
    });
  });

  document.getElementById("btn-close-modal")?.addEventListener("click", closeModal);
  document.getElementById("btn-cancel-modal")?.addEventListener("click", closeModal);
  document.getElementById("modal-backdrop")?.addEventListener("click", (e) => {
    if (e.target === e.currentTarget) closeModal();
  });
  document.getElementById("device-form")?.addEventListener("submit", (e) => void handleModalSubmit(e));

  document.getElementById("f-host")?.addEventListener("paste", () => {
    setTimeout(() => {
      const hostEl = document.getElementById("f-host") as HTMLInputElement | null;
      const portEl = document.getElementById("f-port") as HTMLInputElement | null;
      if (!hostEl || !portEl) return;
      const parsed = parseEndpointInput(hostEl.value);
      if (parsed.port) {
        hostEl.value = parsed.host;
        portEl.value = String(parsed.port);
      }
    }, 0);
  });

  const cancelDel = () => {
    deletingId = null;
    render();
  };
  document.getElementById("btn-cancel-delete")?.addEventListener("click", cancelDel);
  document.getElementById("btn-keep-device")?.addEventListener("click", cancelDel);
  document.getElementById("delete-backdrop")?.addEventListener("click", (e) => {
    if (e.target === e.currentTarget) cancelDel();
  });
  document.getElementById("btn-confirm-delete")?.addEventListener("click", () => void confirmDelete());
}

async function init() {
  render();
  try {
    devices = await loadDevices();
  } catch (err) {
    showToast(t().errLoad(String(err)), "error");
    devices = [];
  }
  render();
  if (devices.length > 0) {
    void refreshAllStatuses();
  }
  void runDiscovery(true);
}

void init();
