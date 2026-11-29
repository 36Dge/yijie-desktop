import { desktopRelease } from "../data/desktop-release";

async function readMainChannel(signal: AbortSignal): Promise<{ channel?: unknown; version?: unknown } | null> {
  // A packaged macOS WebView reads the shipped index without an HTTP origin.
  if (window.location.protocol === "tauri:") return (await import("../../public/releases/main.json")).default;
  const response = await fetch(`${import.meta.env.BASE_URL}releases/main.json`, { cache: "no-store", signal });
  if (!response.ok) throw new Error("版本信息暂不可用");
  return response.json();
}

/** Check the local Main distribution catalog without starting an installation. */
export async function checkDesktopUpdate(signal: AbortSignal): Promise<string | null> {
  const entry = await readMainChannel(signal);
  if (entry?.channel !== desktopRelease.channel || typeof entry.version !== "string" ||
      !/^\d{1,6}\.\d{1,6}\.\d{1,6}$/.test(entry.version)) throw new Error("版本信息无效");
  const installed = desktopRelease.version.split(".").map(Number);
  const latest = entry.version.split(".").map(Number);
  const difference = latest.findIndex((part, index) => part !== installed[index]);
  return difference >= 0 && latest[difference] > installed[difference] ? `${entry.version} ${entry.channel}` : null;
}
