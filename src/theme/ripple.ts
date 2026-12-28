import { motionReduced } from "./motion";

/** Onda en el punto del clic de cualquier botón. Va en una capa aparte: no toca el árbol de React. */
export function installRipple() {
  document.addEventListener("pointerdown", (e) => {
    const button = e.button === 0 && (e.target as Element).closest("button:not(:disabled)");
    if (!button || motionReduced()) return;
    const box = button.getBoundingClientRect();
    const [x, y] = [e.clientX - box.left, e.clientY - box.top];
    // Radio hasta la esquina más lejana: la onda cubre siempre el botón entero.
    const r = Math.hypot(Math.max(x, box.width - x), Math.max(y, box.height - y));
    const clip = document.createElement("span");
    clip.className = "ripple";
    clip.style.cssText = `left:${box.left}px;top:${box.top}px;width:${box.width}px;height:${box.height}px;border-radius:${getComputedStyle(button).borderRadius}`;
    const wave = document.createElement("i");
    wave.style.cssText = `left:${x - r}px;top:${y - r}px;width:${2 * r}px;height:${2 * r}px`;
    clip.append(wave);
    (button.closest("dialog") ?? document.body).append(clip); // un diálogo tapa todo lo demás
    setTimeout(() => clip.remove(), 600);
  });
}
