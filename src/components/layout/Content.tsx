import { useState } from "react";

/**
 * Zona con desplazamiento. Al bajar, la cabecera de la pantalla sale de la vista y aparece una
 * franja con el título: deja sitio a los botones de la ventana y sirve para arrastrarla. Es la
 * única pieza fija con desenfoque en vivo: pequeña, y solo se redibuja al desplazar.
 */
export default function Content({ title, children }: { title: string; children: React.ReactNode }) {
  const [scrolled, setScrolled] = useState(false);
  return (
    <div className="relative min-w-0 flex-1">
      <div
        data-tauri-drag-region="deep"
        aria-hidden
        className={`absolute inset-x-0 top-0 z-20 flex items-center text-sm font-semibold text-ink transition-opacity duration-150 ${
          scrolled ? "h-17 border-b border-line bg-base/72 px-4 backdrop-blur-xl" : "h-3.5 opacity-0"
        }`}
      >
        {scrolled && title}
      </div>
      <main className="h-full overflow-y-auto" onScroll={(e) => setScrolled(e.currentTarget.scrollTop > 80)}>
        {children}
      </main>
    </div>
  );
}
