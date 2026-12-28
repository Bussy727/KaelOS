import { useLayoutEffect, useRef, useState } from "react";
import { TriangleExclamationPoint } from "lucide-react";
import Panel from "./hud/Panel";

/**
 * Diálogo modal. `Escape` o el fondo cancelan. Es el `<dialog>` del navegador: retiene el foco,
 * deja inerte lo de detrás y al cerrarse devuelve el foco a donde estaba.
 */
export function Dialog({
  title,
  tone = "default",
  onCancel,
  children,
  actions,
}: {
  title: string;
  tone?: "default" | "danger";
  onCancel: () => void;
  children: React.ReactNode;
  actions: React.ReactNode;
}) {
  const ref = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const dialog = ref.current;
    dialog?.showModal();
    return () => dialog?.close();
  }, []);

  return (
    <dialog
      ref={ref}
      aria-label={title}
      onCancel={(e) => {
        e.preventDefault();
        onCancel();
      }}
      onClick={onCancel}
      className="hud-dialog anim-fade flex items-center justify-center bg-black/45 p-6 text-inherit backdrop-blur-sm"
    >
      <div
        onClick={(e) => e.stopPropagation()}
        className="anim-pop flex max-h-full w-full max-w-lg"
      >
        <Panel
          tone={tone === "danger" ? "danger" : "accent"}
          className="max-h-full w-full bg-solid!"
          bodyClassName="min-h-0"
          as="div"
        >
          <h2 className="flex items-center gap-2 text-base font-semibold text-ink">
            {tone === "danger" && <TriangleExclamationPoint className="size-4 text-danger" aria-label="Peligro" />}
            {title}
          </h2>
          <div className="flex min-h-0 flex-col gap-3 overflow-y-auto text-sm text-ink-2">{children}</div>
          <div className="flex justify-end gap-2">{actions}</div>
        </Panel>
      </div>
    </dialog>
  );
}

export function Button({
  variant = "ghost",
  ...props
}: React.ButtonHTMLAttributes<HTMLButtonElement> & { variant?: "ghost" | "primary" | "danger" }) {
  const cls = {
    ghost: "bg-base/75 text-ink ring-line-strong hover:bg-solid",
    // Relleno algo más oscuro que el acento para que el texto blanco pase AA.
    primary: "hud-lit text-white ring-transparent hover:brightness-115",
    danger: "bg-danger/20 text-danger-soft ring-danger/50 hover:bg-danger/30",
  }[variant];
  return (
    <button
      type="button"
      {...props}
      className={`inline-flex shrink-0 items-center gap-2 rounded-full px-4 py-2 text-xs font-semibold ring-1 disabled:cursor-not-allowed disabled:opacity-40 ${cls} ${props.className ?? ""}`}
    />
  );
}

export function Check({ checked, onChange, children }: { checked: boolean; onChange: (v: boolean) => void; children: React.ReactNode }) {
  return (
    <label className="flex cursor-pointer items-start gap-2 text-xs text-ink">
      <input type="checkbox" checked={checked} onChange={(e) => onChange(e.target.checked)} className="mt-0.5 accent-accent" />
      <span>{children}</span>
    </label>
  );
}

const WORD = "ACEPTO";

/** Doble confirmación de la sección Avanzado: leer los riesgos y, aparte, escribir la palabra. */
export function RiskDialog({
  title,
  notice,
  risks,
  confirmLabel,
  onCancel,
  onConfirm,
}: {
  title: string;
  /** Aviso propio de este equipo, encima de los riesgos. */
  notice?: React.ReactNode;
  risks: string[];
  confirmLabel: string;
  onCancel: () => void;
  onConfirm: () => void;
}) {
  const [step, setStep] = useState<1 | 2>(1);
  const [read, setRead] = useState(false);
  const [typed, setTyped] = useState("");
  return (
    <Dialog
      title={title}
      tone="danger"
      onCancel={onCancel}
      actions={
        <>
          <Button onClick={onCancel}>Cancelar</Button>
          {step === 1 ? (
            <Button variant="danger" disabled={!read} onClick={() => setStep(2)}>
              Continuar
            </Button>
          ) : (
            <Button variant="danger" disabled={typed.trim().toUpperCase() !== WORD} onClick={onConfirm}>
              {confirmLabel}
            </Button>
          )}
        </>
      }
    >
      <p className="font-mono text-[10px] uppercase tracking-widest text-danger-soft">Paso {step} de 2</p>
      {step === 1 ? (
        <>
          {notice}
          <ul className="flex list-disc flex-col gap-1.5 pl-5 text-xs text-warn-soft">
            {risks.map((r) => (
              <li key={r}>{r}</li>
            ))}
          </ul>
          <Check checked={read} onChange={setRead}>
            He leído los riesgos y entiendo lo que cambia.
          </Check>
        </>
      ) : (
        <label className="flex flex-col gap-2 text-xs">
          <span>
            Escribe <strong className="font-mono text-ink">{WORD}</strong> para confirmar.
          </span>
          <input
            autoFocus
            value={typed}
            onChange={(e) => setTyped(e.target.value)}
            className="rounded-xl bg-black/40 px-3 py-2 font-mono text-sm text-ink ring-1 ring-line-strong outline-none focus:ring-danger/60"
          />
        </label>
      )}
    </Dialog>
  );
}
