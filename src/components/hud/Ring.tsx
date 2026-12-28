const RADIUS = 52;
const LENGTH = 2 * Math.PI * RADIUS;

/** Anillo de un valor (`value` 0–1; `null` = sin datos). La cifra va dentro o al lado, como texto. */
export default function Ring({
  value,
  color = "var(--accent)",
  size = "lg",
  children,
}: {
  value: number | null;
  color?: string;
  size?: "sm" | "lg";
  children?: React.ReactNode;
}) {
  const stroke = size === "sm" ? 13 : 9;
  return (
    <div className={`relative grid shrink-0 place-items-center rounded-full ${size === "sm" ? "size-13" : "size-36 bg-base/70"}`}>
      <svg viewBox="0 0 120 120" className="absolute inset-0 -rotate-90" aria-hidden>
        <circle cx="60" cy="60" r={RADIUS} fill="none" stroke="var(--line-strong)" strokeWidth={stroke} />
        {value != null && value > 0 && (
          <circle
            cx="60"
            cy="60"
            r={RADIUS}
            fill="none"
            stroke={color}
            strokeWidth={stroke}
            strokeLinecap="round"
            strokeDasharray={`${LENGTH * Math.min(1, value)} ${LENGTH}`}
          />
        )}
      </svg>
      <div className="text-center">{children}</div>
    </div>
  );
}
