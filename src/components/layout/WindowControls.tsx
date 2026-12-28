import { useEffect } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Minus, Square, X } from "lucide-react";
import { ThemeMenu } from "../hud/ThemePicker";

/** Tema, minimizar, maximizar y cerrar, flotando sobre la cabecera. No hay barra de título. */
export default function WindowControls() {
  // Maximizada no lleva borde ni esquinas (App.css, .win).
  useEffect(() => {
    const win = getCurrentWindow();
    const sync = () =>
      win
        .isMaximized()
        .then((on) => document.documentElement.toggleAttribute("data-maximized", on))
        .catch(console.error);
    sync();
    const off = win.onResized(sync);
    return () => void off.then((stop) => stop()).catch(console.error);
  }, []);

  return (
    <div className="absolute right-9 top-6 z-30 flex gap-0.5 rounded-full border border-line-strong bg-base/70 p-1">
      <ThemeMenu />
      <Control label="Minimizar" onClick={() => getCurrentWindow().minimize()}>
        <Minus className="size-3.5" aria-hidden />
      </Control>
      <Control label="Maximizar o restaurar" onClick={() => getCurrentWindow().toggleMaximize()}>
        <Square className="size-3" aria-hidden />
      </Control>
      <Control label="Cerrar" danger onClick={() => getCurrentWindow().close()}>
        <X className="size-4" aria-hidden />
      </Control>
    </div>
  );
}

function Control({ label, danger, onClick, children }: { label: string; danger?: boolean; onClick: () => void; children: React.ReactNode }) {
  return (
    <button
      aria-label={label}
      title={label}
      onClick={onClick}
      className={`grid h-7 w-8 place-items-center text-ink-2 hover:text-white ${danger ? "hover:bg-[#c42b1c]" : "hover:bg-white/12"}`}
    >
      {children}
    </button>
  );
}
