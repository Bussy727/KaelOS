import { useEffect, useRef, useState } from "react";

export interface Series {
  id: string;
  label: string;
  color: string;
  /** Porcentajes 0–100; `null` = sin dato en esa muestra (hueco en la línea). */
  values: (number | null)[];
}

const HEIGHT = 200;
const PAD = { top: 10, right: 12, bottom: 20, left: 36 };

export const formatPercent = (v: number | null | undefined) => (v == null ? "—" : `${Math.round(v)} %`);

/**
 * Líneas en tiempo real sobre un único eje 0–100 %. La muestra más reciente
 * queda pegada a la derecha; el cursor (ratón o flechas) lee todas las series.
 */
export default function LiveChart({
  series,
  capacity,
  intervalSecs,
}: {
  series: Series[];
  capacity: number;
  intervalSecs: number;
}) {
  const box = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(600);
  const [hover, setHover] = useState<number | null>(null);
  const [table, setTable] = useState(false);

  useEffect(() => {
    const el = box.current;
    if (!el) return;
    const observer = new ResizeObserver(([entry]) => setWidth(Math.max(240, entry.contentRect.width)));
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const length = Math.max(0, ...series.map((s) => s.values.length));
  const plotW = width - PAD.left - PAD.right;
  const plotH = HEIGHT - PAD.top - PAD.bottom;
  const x = (i: number) => PAD.left + ((capacity - length + i) / (capacity - 1)) * plotW;
  const y = (v: number) => PAD.top + (1 - v / 100) * plotH;

  const path = (values: (number | null)[]) => {
    let pen = false;
    return values
      .map((v, i) => {
        if (v == null) {
          pen = false;
          return "";
        }
        const cmd = `${pen ? "L" : "M"}${x(i).toFixed(1)},${y(v).toFixed(1)}`;
        pen = true;
        return cmd;
      })
      .join("");
  };

  const index = hover == null || length === 0 ? null : Math.min(length - 1, Math.max(0, hover));
  const secondsAgo = (i: number) => Math.round((length - 1 - i) * intervalSecs);

  function onMove(e: React.PointerEvent<SVGSVGElement>) {
    const px = e.clientX - e.currentTarget.getBoundingClientRect().left;
    setHover(Math.round(((px - PAD.left) / plotW) * (capacity - 1)) - (capacity - length));
  }

  function onKey(e: React.KeyboardEvent) {
    if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
    e.preventDefault();
    const from = index ?? length - 1;
    setHover(Math.min(length - 1, Math.max(0, from + (e.key === "ArrowLeft" ? -1 : 1))));
  }

  return (
    <div className="flex flex-col gap-3">
      <div className="flex flex-wrap items-center gap-x-5 gap-y-1 text-xs">
        {series.map((s) => (
          <span key={s.id} className="flex items-center gap-2">
            <span className="h-0.5 w-4 rounded-full" style={{ background: s.color }} />
            <span className="text-ink-2">{s.label}</span>
            <span className="font-semibold tabular-nums text-ink">{formatPercent(s.values[s.values.length - 1])}</span>
          </span>
        ))}
        <button
          onClick={() => setTable((t) => !t)}
          aria-pressed={table}
          className="ml-auto px-2 py-0.5 text-[11px] text-ink-2 ring-1 ring-line-strong hover:text-ink"
        >
          {table ? "Ver gráfica" : "Ver tabla"}
        </button>
      </div>

      {/* El contenedor se mide siempre; la tabla solo oculta el SVG. */}
      <div ref={box} className="relative w-full min-w-0" style={{ height: HEIGHT }}>
        {table ? (
          <table className="w-full text-left text-xs">
            <thead className="text-ink-3">
              <tr>
                <th className="py-1 font-medium">Serie</th>
                <th className="py-1 font-medium">Actual</th>
                <th className="py-1 font-medium">Media</th>
                <th className="py-1 font-medium">Máximo</th>
              </tr>
            </thead>
            <tbody className="font-mono text-ink">
              {series.map((s) => {
                const known = s.values.filter((v): v is number => v != null);
                return (
                  <tr key={s.id} className="border-t border-line">
                    <td className="py-1.5 font-sans text-ink-2">{s.label}</td>
                    <td>{formatPercent(s.values[s.values.length - 1])}</td>
                    <td>{formatPercent(known.length ? known.reduce((a, b) => a + b, 0) / known.length : null)}</td>
                    <td>{formatPercent(known.length ? Math.max(...known) : null)}</td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        ) : (
          <svg
            width={width}
            height={HEIGHT}
            role="img"
            aria-label={`Uso en los últimos ${Math.round(capacity * intervalSecs)} segundos`}
            tabIndex={0}
            onPointerMove={onMove}
            onPointerLeave={() => setHover(null)}
            onKeyDown={onKey}
            onBlur={() => setHover(null)}
            className="absolute inset-0 touch-none outline-none focus-visible:ring-1 focus-visible:ring-accent/50"
          >
            {[0, 25, 50, 75, 100].map((tick) => (
              <g key={tick}>
                <line x1={PAD.left} x2={width - PAD.right} y1={y(tick)} y2={y(tick)} stroke="rgb(255 255 255 / 0.06)" strokeDasharray="2 4" />
                <text x={PAD.left - 8} y={y(tick) + 3} textAnchor="end" className="fill-ink-3 text-[10px]">
                  {tick}%
                </text>
              </g>
            ))}
            <text x={PAD.left} y={HEIGHT - 5} className="fill-ink-3 text-[10px]">
              hace {Math.round((capacity - 1) * intervalSecs)} s
            </text>
            <text x={width - PAD.right} y={HEIGHT - 5} textAnchor="end" className="fill-ink-3 text-[10px]">
              ahora
            </text>
            {series.map((s) => (
              <path
                key={s.id}
                d={path(s.values)}
                fill="none"
                stroke={s.color}
                strokeWidth={2}
                strokeLinejoin="round"
                strokeLinecap="round"
              />
            ))}
            {index != null && (
              <g>
                <line x1={x(index)} x2={x(index)} y1={PAD.top} y2={PAD.top + plotH} stroke="rgb(255 255 255 / 0.25)" />
                {series.map((s) => {
                  const v = s.values[index];
                  return v == null ? null : (
                    <circle key={s.id} cx={x(index)} cy={y(v)} r={4} fill={s.color} style={{ stroke: "var(--panel)" }} strokeWidth={2} />
                  );
                })}
              </g>
            )}
          </svg>
        )}
        {!table && index != null && (
          <div
            className="pointer-events-none absolute top-2 z-10 rounded-xl bg-solid px-3 py-2 text-xs shadow-xl ring-1 ring-line-strong"
            style={x(index) > width / 2 ? { right: width - x(index) + 12 } : { left: x(index) + 12 }}
          >
            <p className="mb-1 text-[10px] text-ink-3">
              {secondsAgo(index) === 0 ? "ahora" : `hace ${secondsAgo(index)} s`}
            </p>
            {series.map((s) => (
              <p key={s.id} className="flex items-center gap-2 whitespace-nowrap">
                <span className="h-0.5 w-3 rounded-full" style={{ background: s.color }} />
                <span className="font-mono text-ink">{formatPercent(s.values[index])}</span>
                <span className="text-ink-2">{s.label}</span>
              </p>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
