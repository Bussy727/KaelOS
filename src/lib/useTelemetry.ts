import { useEffect, useState } from "react";
import { monitor, type TelemetrySample } from "./api";

export const HISTORY_LENGTH = 60;
export const INTERVAL_MS = 1500;

// Fuera del componente: el historial sobrevive al cambiar de página.
let history: TelemetrySample[] = [];

/**
 * Sondea solo mientras hay alguien mirando: se detiene al desmontar y no pide
 * muestras con la ventana oculta o minimizada.
 */
export function useTelemetry() {
  const [samples, setSamples] = useState<TelemetrySample[]>(history);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    let timer: number | undefined;

    async function tick() {
      let delay = INTERVAL_MS;
      if (!document.hidden) {
        try {
          const sample = await monitor.telemetry();
          if (!alive) return;
          const last = history[history.length - 1];
          // Tras una pausa larga el historial anterior ya no es continuo.
          if (last && sample.timestampMs - last.timestampMs > INTERVAL_MS * 4) history = [];
          history = [...history, sample].slice(-HISTORY_LENGTH);
          setSamples(history);
          setError(null);
          // La primera lectura no trae uso de CPU: pedir la segunda enseguida.
          if (sample.cpuPercent === null) delay = 500;
        } catch (e) {
          if (alive) setError(String(e));
          delay = INTERVAL_MS * 3;
        }
      }
      if (alive) timer = window.setTimeout(tick, delay);
    }

    tick();
    return () => {
      alive = false;
      window.clearTimeout(timer);
    };
  }, []);

  return { samples, latest: samples[samples.length - 1] ?? null, error };
}
