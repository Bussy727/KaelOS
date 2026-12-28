import type { LucideIcon } from "lucide-react";
import Panel from "../hud/Panel";

/** Tarjeta de Inicio: un panel con icono y título. */
export default function Card({
  title,
  description,
  icon,
  aside,
  children,
}: {
  title: string;
  description?: string;
  icon: LucideIcon;
  aside?: React.ReactNode;
  children: React.ReactNode;
}) {
  return (
    <Panel title={title} description={description} icon={icon} aside={aside}>
      {children}
    </Panel>
  );
}
