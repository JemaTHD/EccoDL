import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { t } from "./i18n/index.svelte";

export interface EngineStatus {
  installed: boolean;
  version: string | null;
}

export interface Entry {
  id: string;
  title: string;
  channel: string;
  duration: number | null;
  available: boolean;
}

export interface Analysis {
  isPlaylist: boolean;
  title: string;
  channel: string;
  entries: Entry[];
}

export type TrackState = "idle" | "queued" | "downloading" | "converting" | "done" | "skipped" | "error" | "cancelled";

export interface TrackEvent {
  id: string;
  state: TrackState;
  percent: number;
  message: string | null;
  file: string | null;
}

export interface Finished {
  done: number;
  skipped: number;
  failed: number;
  cancelled: boolean;
  folder: string;
}

export interface Job {
  tracks: { id: string; index: number }[];
  format: "mp3" | "m4a";
  dest: string;
  subfolder: boolean;
  isPlaylist: boolean;
  playlistTitle: string;
  total: number;
  forcePlaylistAlbum: boolean;
  channels: string[];
  lang: string;
}

export const engineStatus = () => invoke<EngineStatus>("engine_status");
export const installEngine = () => invoke<EngineStatus>("install_engine");
export const updateEngine = () => invoke<void>("update_engine");
export const analyze = (url: string) => invoke<Analysis>("analyze", { url });
export const startDownload = (job: Job) => invoke<string>("start_download", { job });
export const cancelDownload = () => invoke<void>("cancel_download");
export const defaultFolder = () => invoke<string>("default_folder");
export const openFolder = (path: string) => invoke<void>("open_folder", { path });

export const on = <T>(event: string, cb: (p: T) => void): Promise<UnlistenFn> =>
  listen<T>(event, (e) => cb(e.payload));

export async function pickFolder(current: string): Promise<string | null> {
  const { open } = await import("@tauri-apps/plugin-dialog");
  const r = await open({ directory: true, defaultPath: current || undefined, title: t("dialog.pickFolder") });
  return typeof r === "string" ? r : null;
}

export async function windowAction(a: "minimize" | "close") {
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  await getCurrentWindow()[a]();
}

export const thumb = (id: string) => `https://i.ytimg.com/vi/${id}/mqdefault.jpg`;

export function fmtDuration(sec: number | null | undefined): string {
  if (!sec || !isFinite(sec)) return "";
  const s = Math.round(sec);
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const r = s % 60;
  return h ? `${h}:${String(m).padStart(2, "0")}:${String(r).padStart(2, "0")}` : `${m}:${String(r).padStart(2, "0")}`;
}

export function fmtTotal(sec: number): string {
  const m = Math.round(sec / 60);
  if (m < 60) return t("time.min", { n: m });
  return t("time.h", { h: Math.floor(m / 60), m: String(m % 60).padStart(2, "0") });
}

/** Réglages gardés d'une fois sur l'autre. */
export function loadSetting<T>(key: string, fallback: T): T {
  try {
    const v = localStorage.getItem("eccodl." + key);
    return v === null ? fallback : (JSON.parse(v) as T);
  } catch {
    return fallback;
  }
}
export function saveSetting(key: string, v: unknown) {
  try {
    localStorage.setItem("eccodl." + key, JSON.stringify(v));
  } catch {
    /* rien */
  }
}

// ------------------------------------------------------------ MusicBrainz

export interface Proposal {
  appliquer: string;
  statut: "sur" | "a_verifier" | "non_trouve" | string;
  confiance: string;
  remarque: string;
  chemin: string;
  ancien_titre: string;
  nouveau_titre: string;
  ancien_artiste: string;
  nouveau_artiste: string;
  ancien_album: string;
  nouvel_album: string;
  nouvel_artiste_album: string;
  ancienne_piste: string;
  nouvelle_piste: string;
  ancienne_annee: string;
  nouvelle_annee: string;
  type_sortie: string;
  mbid_recording: string;
  mbid_release_group: string;
  url_pochette: string;
}

export interface MbProgress {
  phase: "scan" | "search" | "apply";
  done: number;
  total: number;
  current: string;
}

export interface ApplyResult {
  changed: number;
  covers: number;
  failed: string[];
  backup: string;
}

export const mbLoad = (folder: string) => invoke<Proposal[] | null>("mb_load", { folder });
export const mbAnalyze = (folder: string) => invoke<Proposal[]>("mb_analyze", { folder });
export const mbApply = (folder: string, chemins: string[]) => invoke<ApplyResult>("mb_apply", { folder, chemins });
export const mbRestore = (folder: string) => invoke<number>("mb_restore", { folder });
export const mbCancel = () => invoke<void>("mb_cancel");
export const mbCsvPath = (folder: string) => invoke<string>("mb_csv_path", { folder });
