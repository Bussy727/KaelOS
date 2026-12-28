/** Barra segmentada. `value` entre 0 y 1; `null` = sin datos (vacía). */
export default function SegBar({
  value,
  color = "var(--accent)",
  label,
  className = "",
}: {
  value: number | null;
  color?: string;
  label: string;
  className?: string;
}) {
  const percent = value == null ? 0 : Math.round(Math.min(1, Math.max(0, value)) * 100);
  return (
    <div
      role="meter"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={value == null ? undefined : percent}
      aria-valuetext={value == null ? "Sin datos" : `${percent} %`}
      className={`hud-seg ${className}`}
      style={{ "--seg-color": color } as React.CSSProperties}
    >
      <i style={{ "--v": percent / 100 } as React.CSSProperties} />
    </div>
  );
}
