export type StreamQuality = "720p" | "1080p" | "480p" | "snapshot";

export interface DeviceConfig {
  id: string;
  name: string;
  host: string;
  port: number;
  mac_address: string | null;
  start_fullscreen: boolean;
  stream_quality: StreamQuality;
}

export interface DeviceStatus {
  online: boolean;
  latency_ms: number | null;
  model: string | null;
  error: string | null;
}

export interface DeviceRuntimeState {
  checking: boolean;
  status: DeviceStatus | null;
}

export interface DiscoveredDevice {
  name: string;
  host: string;
  port: number;
  model: string | null;
  device: string | null;
  source: string;
  latency_ms: number | null;
}

export interface DeviceInfo {
  model: string;
  manufacturer: string;
  device: string;
  android_version: string;
  sdk_version: string;
  build_id: string;
  width: number;
  height: number;
  ip_address: string;
  storage_summary: string;
  memory_summary: string;
  foreground_app: string;
  uptime: string;
}

export interface AppEntry {
  package_name: string;
  is_system: boolean;
}

export interface ViewerLaunchInfo {
  window_label: string;
  stream_url: string;
  snapshot_url: string;
  token: string;
  ffmpeg_available: boolean;
}

export type ControlMessage =
  | { type: "key"; keycode: number }
  | { type: "text"; text: string }
  | { type: "touch"; action: 0 | 1 | 2; x: number; y: number; width: number; height: number }
  | { type: "scroll"; x: number; y: number; width: number; height: number; amount: number }
  | { type: "resetVideo" };
