import { useEffect, useState } from "react";

// Siempre las mismas estrellas (generador con semilla): el cielo no cambia al volver a abrir.
let seed = 7;
const random = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
const STARS = Array.from({ length: 70 }, () => ({
  x: random() * 1600,
  y: random() * 1000,
  r: 0.4 + random() ** 3 * 1.1,
  o: 0.12 + random() * 0.45,
}));

/** Cielo de la ventana: estrellas fijas (sin coste) y alguna fugaz. */
export function Sky() {
  return (
    <>
      <svg viewBox="0 0 1600 1000" preserveAspectRatio="xMidYMid slice" className="absolute inset-0 size-full" fill="white">
        {STARS.map((s, i) => (
          <circle key={i} cx={s.x} cy={s.y} r={s.r} opacity={s.o} />
        ))}
      </svg>
      <ShootingStars />
    </>
  );
}

/**
 * Una estrella fugaz cada 8-20 s, de un solo disparo: entre una y otra no hay animación ni
 * fotogramas que dibujar. Con la ventana sin foco (jugando, por ejemplo) no sale ninguna.
 */
export function ShootingStars() {
  const [star, setStar] = useState({ id: 0, style: {} as React.CSSProperties });
  useEffect(() => {
    const timer = setTimeout(
      () =>
        setStar((s) =>
          document.hasFocus()
            ? {
                id: s.id + 1,
                style: {
                  left: `${5 + Math.random() * 65}%`,
                  top: `${Math.random() * 55}%`,
                  "--angle": `${14 + Math.random() * 18}deg`,
                  "--travel": `${260 + Math.random() * 260}px`,
                } as React.CSSProperties,
              }
            : { ...s },
        ),
      8000 + Math.random() * 12000,
    );
    return () => clearTimeout(timer);
  }, [star]);
  return star.id > 0 && <i key={star.id} aria-hidden className="star" style={star.style} />;
}
