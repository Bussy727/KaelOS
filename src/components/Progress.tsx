import type { StepEvent } from "../lib/api";

export default function Progress({ step, label }: { step: StepEvent | null; label: string }) {
  const percent = step && step.total > 0 ? Math.round((step.done / step.total) * 100) : 0;
  return (
    <div className="flex flex-col gap-2 rounded-2xl border border-line bg-panel px-4 py-3">
      <p className="flex justify-between gap-3 text-xs text-accent-soft">
        <span className="truncate">{step ? step.name : label}</span>
        {step && (
          <span className="font-mono">
            {step.done + 1}/{step.total}
          </span>
        )}
      </p>
      <div
        role="progressbar"
        aria-label={label}
        aria-valuenow={percent}
        aria-valuemin={0}
        aria-valuemax={100}
        className="hud-seg"
      >
        <i style={{ "--v": Math.max(percent, 4) / 100 } as React.CSSProperties} />
      </div>
    </div>
  );
}
