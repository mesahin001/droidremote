import { Channel, invoke } from "@tauri-apps/api/core";
import type {
  AppEntry,
  ControlMessage,
  DeviceConfig,
  DeviceInfo,
  DeviceStatus,
  DiscoveredDevice,
  ViewerLaunchInfo,
} from "./types";

export async function loadDevices(): Promise<DeviceConfig[]> {
  return invoke<DeviceConfig[]>("load_devices");
}

export async function saveDevices(devices: DeviceConfig[]): Promise<DeviceConfig[]> {
  return invoke<DeviceConfig[]>("save_devices", { devices });
}

export async function checkDeviceOnline(host: string, port: number): Promise<DeviceStatus> {
  return invoke<DeviceStatus>("check_device_online", { host, port });
}

export async function sendWol(macAddress: string): Promise<void> {
  return invoke<void>("send_wol", { macAddress });
}

export async function discoverDevices(): Promise<DiscoveredDevice[]> {
  return invoke<DiscoveredDevice[]>("discover_devices");
}

export async function openDeviceSession(device: DeviceConfig): Promise<ViewerLaunchInfo> {
  return invoke<ViewerLaunchInfo>("open_device_session", { device });
}

export async function getSessionDevice(sessionId: string): Promise<DeviceConfig> {
  return invoke<DeviceConfig>("get_session_device", { sessionId });
}

export async function toggleViewerFullscreen(): Promise<boolean> {
  return invoke<boolean>("toggle_viewer_fullscreen");
}

export async function closeViewerWindow(): Promise<void> {
  return invoke<void>("close_viewer_window");
}

export async function adbSaveScreenshot(
  host: string,
  port: number,
  deviceName: string
): Promise<string> {
  return invoke<string>("adb_save_screenshot", { host, port, deviceName });
}

export async function adbGetDeviceInfo(host: string, port: number): Promise<DeviceInfo> {
  return invoke<DeviceInfo>("adb_get_device_info", { host, port });
}

export async function adbInputTap(
  host: string,
  port: number,
  x: number,
  y: number
): Promise<void> {
  return invoke<void>("adb_input_tap", { host, port, x, y });
}

export async function adbInputSwipe(
  host: string,
  port: number,
  x1: number,
  y1: number,
  x2: number,
  y2: number,
  durationMs: number
): Promise<void> {
  return invoke<void>("adb_input_swipe", { host, port, x1, y1, x2, y2, durationMs });
}

export async function adbInputKeyevent(
  host: string,
  port: number,
  keycode: number
): Promise<void> {
  return invoke<void>("adb_input_keyevent", { host, port, keycode });
}

export async function adbInputText(host: string, port: number, text: string): Promise<void> {
  return invoke<void>("adb_input_text", { host, port, text });
}

export async function adbListApps(
  host: string,
  port: number,
  includeSystem: boolean
): Promise<AppEntry[]> {
  return invoke<AppEntry[]>("adb_list_apps", { host, port, includeSystem });
}

export async function adbLaunchApp(
  host: string,
  port: number,
  packageName: string
): Promise<string> {
  return invoke<string>("adb_launch_app", { host, port, packageName });
}

export async function adbForceStopApp(
  host: string,
  port: number,
  packageName: string
): Promise<void> {
  return invoke<void>("adb_force_stop_app", { host, port, packageName });
}

export async function adbUninstallApp(
  host: string,
  port: number,
  packageName: string
): Promise<string> {
  return invoke<string>("adb_uninstall_app", { host, port, packageName });
}

export async function adbInstallApkBytes(
  host: string,
  port: number,
  bytes: number[]
): Promise<string> {
  return invoke<string>("adb_install_apk_bytes", { host, port, bytes });
}

export async function adbShellExec(
  host: string,
  port: number,
  command: string
): Promise<string> {
  return invoke<string>("adb_shell_exec", { host, port, command });
}

/** Starts the low-latency stream. `onPacket` gets raw scrcpy packets, then null when it ends. */
export async function scrcpyStart(
  sessionId: string,
  quality: string,
  onPacket: (packet: Uint8Array | null) => void
): Promise<void> {
  const channel = new Channel<ArrayBuffer | number[]>((data) => {
    const packet = new Uint8Array(data);
    onPacket(packet.length > 1 ? packet : null);
  });
  return invoke<void>("scrcpy_start", { sessionId, quality, onPacket: channel });
}

/** Resolves to false when no low-latency stream is running. */
export async function scrcpyInput(sessionId: string, message: ControlMessage): Promise<boolean> {
  return invoke<boolean>("scrcpy_input", { sessionId, message });
}

export async function scrcpyStop(sessionId: string): Promise<void> {
  return invoke<void>("scrcpy_stop", { sessionId });
}
