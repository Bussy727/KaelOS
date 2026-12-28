// Contrato IPC con src-tauri/src/commands.rs. El frontend solo envía ids.
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type SnapshotStatus = "pending" | "applied" | "failed" | "reverted";

export interface SnapshotView {
  id: number;
  tweakId: string;
  targetKind: string;
  location: string;
  valueName: string;
  previous: string;
  applied: string | null;
  keyCreated: boolean;
  status: SnapshotStatus;
  error: string | null;
  appVersion: string;
  createdAt: string;
  updatedAt: string;
}

export interface SystemStatus {
  elevated: boolean;
  dbPath: string | null;
  dbError: string | null;
  recovered: number;
  /** `backups.db` dañada: se trabaja sobre una copia y no se aplica nada. */
  recovery: { copy: string; reason: string } | null;
  appVersion: string;
  /** Quien tiene la sesión, si la app se elevó con otra cuenta. */
  foreignSession: string | null;
  /** Windows con KaelOS instalado. En otro, la app solo enseña las copias. */
  kaelos: boolean;
}

export interface RestoreSummary {
  restored: number[];
  failed: [number, string][];
}

export type RestoreOutcome = "created" | "skipped_recent" | "unverified" | "disabled" | "not_elevated" | "failed";

export interface RestorePointResult {
  outcome: RestoreOutcome;
  method: string;
  sequence: number | null;
  message: string;
}

export interface RestorePointRecord {
  id: number;
  createdAt: string;
  method: string;
  outcome: RestoreOutcome;
  sequence: number | null;
  message: string;
}

export type RestoreStage = "checking" | "creating" | "verifying" | "fallback";

export const api = {
  systemStatus: () => invoke<SystemStatus>("system_status"),
  backupsList: () => invoke<SnapshotView[]>("backups_list"),
  backupsRestore: (id: number) => invoke<void>("backups_restore", { id }),
  backupsRestoreAll: () => invoke<RestoreSummary>("backups_restore_all"),
  restorePointsList: () => invoke<RestorePointRecord[]>("restore_points_list"),
  createRestorePoint: () => invoke<RestorePointResult>("create_restore_point"),
  onRestoreProgress: (cb: (p: { stage: RestoreStage; message: string }) => void): Promise<UnlistenFn> =>
    listen<{ stage: RestoreStage; message: string }>("restore-point-progress", (e) => cb(e.payload)),
};

/** Fechas ISO-UTC de SQLite → hora local legible. */
export function formatDate(iso: string): string {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return new Intl.DateTimeFormat("es-ES", { dateStyle: "medium", timeStyle: "medium" }).format(d);
}

// ───────────── Entorno, puntuación y telemetría ─────────────

export interface HardwareProfile {
  os: { name: string; displayVersion: string; build: number; ubr: number; isWin11: boolean };
  cpu: {
    vendor: "Intel" | "Amd" | "Other";
    brand: string;
    hybrid: boolean;
    logical: number;
    cores: { efficiencyClass: number; logicalIds: number[]; l3Domain: number }[];
    l3Domains: { sizeBytes: number; cores: number }[];
    x3d: { kind: "none" } | { kind: "uniform" } | { kind: "asymmetric"; vcacheDomain: number };
    processorGroups: number;
  };
  gpus: { name: string; vendor: "Nvidia" | "Amd" | "Intel" | null; dedicatedVramBytes: number }[];
  ram: { totalBytes: number; availableBytes: number };
  formFactor: "Desktop" | "Laptop";
}

/** `null` = no se pudo leer (nunca equivale a "desactivado"). */
export interface SecurityState {
  secureBoot: boolean | null;
  tpm: { present: boolean | null; version: string | null };
  vbsRunning: boolean | null;
  hvciRunning: boolean | null;
}

export interface AntiCheat {
  id: string;
  name: string;
  /** `null` = no se pudo leer. */
  installed: boolean | null;
  running: boolean;
  services: { name: string; state: "Missing" | "Stopped" | "Running" | "Unknown" }[];
}

export interface EnvironmentReport {
  hardware: HardwareProfile;
  security: SecurityState;
  anticheats: AntiCheat[];
}

export type CheckState = "pass" | "fail" | "unknown";

export interface ScoreReport {
  score: number | null;
  /** La misma puntuación en milésimas (875 = 87,5 %). */
  ratioPermille: number | null;
  passed: number;
  failed: number;
  unknown: number;
  checks: {
    id: string;
    category: string;
    title: string;
    weight: number;
    state: CheckState;
    current: string;
    recommended: string;
    /** Tweak que lleva el equipo al valor recomendado, si existe. */
    tweakId: string | null;
  }[];
}

export interface TelemetrySample {
  timestampMs: number;
  cpuPercent: number | null;
  perLogicalPercent: number[];
  ramUsedBytes: number;
  ramTotalBytes: number;
  gpus: {
    name: string;
    usagePercent: number | null;
    temperatureC: number | null;
    vramUsedBytes: number | null;
    vramTotalBytes: number;
  }[];
  disks: { mount: string; totalBytes: number; availableBytes: number; isSsd: boolean | null }[];
  timerResolutionMs: number | null;
  uptimeSecs: number | null;
  processCount: number | null;
}

export const monitor = {
  environment: () => invoke<EnvironmentReport>("environment_report"),
  score: () => invoke<ScoreReport>("optimization_score"),
  telemetry: () => invoke<TelemetrySample>("telemetry_sample"),
};

export function formatBytes(bytes: number, digits = 1): string {
  const gib = bytes / 1024 ** 3;
  if (gib >= 1) return `${gib.toLocaleString("es-ES", { maximumFractionDigits: digits })} GB`;
  return `${Math.round(bytes / 1024 ** 2)} MB`;
}

// ───────────── Catálogo de optimizaciones ─────────────

export type RiskLevel = "safe" | "moderate" | "advanced";
export type TweakState = "applied" | "native" | "available" | "modified" | "unknown";
export type ApplyOutcome = "applied" | "already_applied" | "already_in_desired_state";

export interface ChangeView {
  location: string;
  name: string;
  current: string;
  desired: string;
  satisfied: boolean;
}

export interface TweakView {
  id: string;
  name: string;
  category: string;
  risk: RiskLevel;
  anticheatSafe: boolean;
  anticheatNotes: string;
  description: string;
  expectedImpact: string;
  warnings: string[];
  /** Se aplica durante las partidas del Game Booster. */
  booster: boolean;
  needsReboot: boolean;
  requiresAdmin: boolean;
  /** Opciones excluyentes entre sí (p. ej. "dns"). */
  group: string | null;
  state: TweakState;
  hasBackup: boolean;
  blockedReason: string | null;
  error: string | null;
  changes: ChangeView[];
}

export interface BenchResult {
  when: number;
  cpuSingle: number;
  cpuMulti: number;
  threads: number;
  memoryBandwidthGbs: number;
  memoryLatencyNs: number;
  timerResolutionMs: number | null;
  /** Espera real de un `Sleep(1)` de Windows; falta en resultados antiguos. */
  winSleepAvgMs?: number | null;
  winSleepJitterMs?: number | null;
  diskSeqReadMbs: number | null;
  diskSeqWriteMbs: number | null;
  diskRandReadIops: number | null;
  diskRandWriteIops: number | null;
  diskError: string | null;
  /** Falta en resultados antiguos. */
  score?: BenchScore | null;
}

/** 0–100 por bloque; total ponderado 60/40 (CPU y disco). */
export interface BenchScore {
  total: number;
  cpu: number;
  disk: number | null;
}

export interface BenchHistory {
  previous: BenchResult | null;
  latest: BenchResult | null;
  baseline?: BenchResult | null;
}

export const tweaksApi = {
  list: () => invoke<TweakView[]>("tweaks_list"),
  /** `confirmedAdvanced` solo tras la doble confirmación. */
  apply: (id: string, confirmedAdvanced = false) => invoke<ApplyOutcome>("tweaks_apply", { id, confirmedAdvanced }),
  revert: (id: string) => invoke<void>("tweaks_revert", { id }),
  flushDns: () => invoke<void>("dns_flush"),
  /** Abre C:\\KaelOS_Tools (scripts para aplicar o revertir cada ajuste sin la app). */
  openTools: () => invoke<void>("tools_open"),
};

/** Fondos propios: ids de src/lib/wallpapers.ts. */
export interface GalleryView {
  installed: string[];
  current: string | null;
  hasBackup: boolean;
}

export const wallpapersApi = {
  view: () => invoke<GalleryView>("wallpapers_view"),
  apply: (id: string) => invoke<void>("wallpaper_apply", { id }),
  /** Diálogo de Windows para una imagen propia. Devuelve su nombre, o null si se cancela. */
  pick: () => invoke<string | null>("wallpaper_pick"),
  restore: () => invoke<void>("wallpaper_restore"),
};

// ───────────── Benchmark, limpieza y temporizador ─────────────

export interface StepEvent {
  done: number;
  total: number;
  name: string;
}

const onStep = (event: string) => (cb: (step: StepEvent) => void): Promise<UnlistenFn> =>
  listen<StepEvent>(event, (e) => cb(e.payload));

export const benchmarkApi = {
  history: () => invoke<BenchHistory>("benchmark_history"),
  run: () => invoke<BenchHistory>("benchmark_run"),
  setBaseline: () => invoke<BenchHistory>("benchmark_set_baseline"),
  onProgress: onStep("benchmark-progress"),
};

export interface CleanCategory {
  id: string;
  group: string;
  name: string;
  description: string;
  warning: string | null;
  defaultSelected: boolean;
  bytes: number;
  files: number;
  blockedReason: string | null;
}

export interface CleanReport {
  items: { id: string; name: string; deletedBytes: number; deletedFiles: number; skippedFiles: number; error: string | null }[];
  deletedBytes: number;
}

export const cleanerApi = {
  scan: () => invoke<CleanCategory[]>("cleaner_scan"),
  clean: (ids: string[]) => invoke<CleanReport>("cleaner_clean", { ids }),
  onProgress: onStep("cleaner-progress"),
  purgeMemory: () => invoke<{ standbyBefore: number; standbyAfter: number }>("memory_purge"),
};

export interface TimerStatus {
  held: boolean;
  currentMs: number | null;
  finestMs: number | null;
}

export const timerApi = {
  status: () => invoke<TimerStatus>("timer_status"),
  set: (hold: boolean, confirmed: boolean) => invoke<TimerStatus>("timer_set", { hold, confirmed }),
};

// ───────────── Game Booster, ajustes y bandeja ─────────────

export type GameSource = "steam" | "epic" | "riot" | "battle_net" | "custom";

export interface BoosterConfig {
  enabled: boolean;
  /** Ajustes `Safe` y compatibles del catálogo mientras hay un juego abierto. */
  sessionTweaks: boolean;
  raisePriority: boolean;
  purgeStandby: boolean;
  pausedServices: string[];
}

export interface BoosterStatus {
  settings: BoosterConfig;
  session: { games: string[]; tweaks: string[]; services: string[]; boosted: number; notes: string[] } | null;
  games: { id: string; name: string; source: GameSource; enabled: boolean; running: boolean }[];
  services: { name: string; label: string; description: string; warning: string | null; anticheatSafe: boolean }[];
}

const onSignal = (event: string) => (cb: () => void): Promise<UnlistenFn> => listen(event, () => cb());

export const boosterApi = {
  status: () => invoke<BoosterStatus>("booster_status"),
  configure: (config: BoosterConfig) => invoke<void>("booster_configure", { config }),
  setGame: (id: string, enabled: boolean) => invoke<void>("booster_set_game", { id, enabled }),
  /** Abre el diálogo de Windows; `false` si se cancela. */
  addGame: () => invoke<boolean>("booster_add_game"),
  removeGame: (id: string) => invoke<void>("booster_remove_game", { id }),
  rescan: () => invoke<BoosterStatus>("booster_rescan"),
  onChanged: onSignal("booster-changed"),
};

export type ThemeId = "tactical" | "violet" | "crimson" | "arctic";

export interface AppSettings {
  startMinimized: boolean;
  theme: ThemeId;
  reduceMotion: boolean;
  logonAnimation: boolean;
  autostart: boolean;
  autostartBlocked: string | null;
  dataDir: string | null;
  log: string[];
  appVersion: string;
}

export const settingsApi = {
  get: () => invoke<AppSettings>("settings_get"),
  setStartMinimized: (startMinimized: boolean) => invoke<void>("settings_set", { startMinimized }),
  setTheme: (theme: ThemeId) => invoke<void>("theme_set", { theme }),
  setReduceMotion: (reduce: boolean) => invoke<void>("motion_set", { reduce }),
  setAutostart: (enabled: boolean) => invoke<void>("autostart_set", { enabled }),
  setLogonAnimation: (enabled: boolean) => invoke<void>("logon_animation_set", { enabled }),
  /** Reproduce la animación una vez; falla con motivo si hay Modo Rendimiento o Windows las desactiva. */
  previewLogonAnimation: () => invoke<void>("logon_animation_preview"),
  adoptRecovery: () => invoke<string | null>("recovery_adopt"),
  takeNotice: () => invoke<string | null>("notice_take"),
  onNotice: (cb: (text: string) => void): Promise<UnlistenFn> => listen<string>("app-notice", (e) => cb(e.payload)),
  /** La bandeja cambió algo del sistema: las pantallas deben releer. */
  onSystemChanged: onSignal("system-changed"),
};
