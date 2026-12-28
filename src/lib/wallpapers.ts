// Galería de fondos propios. Los ids son los de src-tauri/src/core/gallery.rs; las miniaturas y las
// versiones desenfocadas las generan scripts/generate_gallery.py y generate_scenes.py junto con el 4K.
const thumbs = import.meta.glob<string>("../assets/wallpapers/*.webp", { eager: true, import: "default" });
const backdrops = import.meta.glob<string>("../assets/backdrops/*.webp", { eager: true, import: "default" });

export interface Wallpaper {
  id: string;
  name: string;
  description: string;
  thumb: string;
  /** Desenfocado y oscurecido: tiñe la ventana. */
  backdrop: string;
}

export const WALLPAPERS: Wallpaper[] = [
  ["topografia", "Topografía", "Curvas de nivel finas sobre negro. El de serie de KaelOS."],
  ["aurora", "Aurora", "Cortinas de luz verde y violeta sobre montañas de noche."],
  ["cumbres", "Cumbres", "Capas de montañas con niebla al atardecer."],
  ["nebulosa", "Nebulosa", "Nubes de gas magenta y azul entre estrellas."],
  ["seda", "Seda", "Pliegues suaves en violeta y rosa."],
  ["orbita", "Órbita", "Un planeta con anillos iluminado de lado."],
  ["facetas", "Facetas", "Triángulos en relieve, de violeta a azul verdoso."],
  ["frecuencia", "Frecuencia", "Líneas de luz que se cruzan en ondas."],
  ["cometa", "Cometa", "Un cometa se parte sobre un lago al anochecer."],
  ["lluvia", "Lluvia", "Un estanque con nenúfares bajo la lluvia."],
  ["petalos", "Pétalos", "Cerezos en flor sobre un lago cubierto de pétalos."],
  ["medianoche", "Medianoche", "La luna llena sobre los tejados de la ciudad."],
  ["neon", "Neón", "Una calle de rótulos luminosos reflejada en el suelo mojado."],
  ["bosque", "Bosque", "Rayos de sol y luces flotando entre árboles viejos."],
  ["pradera", "Pradera", "Un árbol y un campo de flores en un día de verano."],
  ["mar", "Mar", "Un velero cruza el mar al ponerse el sol."],
  ["abismo", "Abismo", "Cascadas y plantas luminosas en un pozo sin fondo."],
  ["eclipse", "Eclipse", "Un sol negro sobre las torres de una ciudad en ruinas."],
  ["fuego", "Fuego", "Un arco de fuego y otro de agua que se persiguen."],
].map(([id, name, description]) => ({
  id,
  name,
  description,
  thumb: thumbs[`../assets/wallpapers/${id}.webp`],
  backdrop: backdrops[`../assets/backdrops/${id}.webp`],
}));
