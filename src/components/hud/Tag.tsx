/** Etiqueta pequeña de texto (estado o dato). El color nunca es la única señal: lleva texto. */
export function Tag({ tone = "quiet", children }: { tone?: "quiet" | "warn" | "ok" | "danger"; children: React.ReactNode }) {
  const cls = {
    quiet: "text-ink-2 ring-line-strong",
    warn: "text-warn ring-warn/35 bg-warn/10",
    ok: "text-ok ring-ok/35 bg-ok/10",
    danger: "text-danger-soft ring-danger/40 bg-danger/10",
  }[tone];
  return <span className={`inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[11px] ring-1 ${cls}`}>{children}</span>;
}
