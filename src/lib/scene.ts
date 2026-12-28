import { createContext, useContext } from "react";
import { WALLPAPERS } from "./wallpapers";

/** Id del fondo puesto; decora la ventana y las cabeceras. `null`: ninguno de los nuestros. */
export const SceneContext = createContext<string | null>(null);

export const sceneOf = (id: string | null) => WALLPAPERS.find((w) => w.id === id) ?? WALLPAPERS[0];

export const useScene = () => sceneOf(useContext(SceneContext));
