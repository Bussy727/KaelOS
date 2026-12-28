/** Aviso con borde de estado; el peligro lleva además franjas. Siempre con icono y texto. */
export default function Banner({
  tone,
  icon,
  children,
  onClose,
}: {
  /** `info`: nota neutra, sin color de estado. */
  tone: "info" | "ok" | "warn" | "danger";
  icon: React.ReactNode;
  children: React.ReactNode;
  onClose?: () => void;
}) {
  const cls = {
    info: "bg-panel text-ink-2 border-line-strong",
    ok: "bg-ok/10 text-ok-soft border-ok/45",
    warn: "bg-warn/10 text-warn-soft border-warn/45",
    danger: "hud-stripes bg-danger/10 text-danger-soft border-danger/50",
  }[tone];
  return (
    <div role={tone === "ok" || tone === "info" ? "status" : "alert"} className={`flex items-start gap-2.5 rounded-2xl border px-4 py-3 text-sm ${cls}`}>
      <span className="mt-0.5">{icon}</span>
      <div className="flex-1">{children}</div>
      {onClose && (
        <button onClick={onClose} className="text-xs opacity-70 hover:opacity-100" aria-label="Cerrar aviso">
          ✕
        </button>
      )}
    </div>
  );
}
