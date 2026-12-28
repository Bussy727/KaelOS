import type { LucideIcon } from "lucide-react";

/** Icono sobre un círculo teñido. Decorativo: el texto de al lado dice qué es. */
export default function IconChip({
  icon: Icon,
  size = "md",
  tone = "accent",
}: {
  icon: LucideIcon;
  size?: "sm" | "md" | "lg";
  tone?: "accent" | "quiet" | "danger";
}) {
  const box = { sm: "size-9", md: "size-10", lg: "size-13" }[size];
  const icon = { sm: "size-4", md: "size-5", lg: "size-6" }[size];
  const color = {
    accent: "bg-accent/20 text-accent-soft",
    quiet: "bg-raised text-ink-2",
    danger: "bg-danger/16 text-danger-soft",
  }[tone];
  return (
    <span aria-hidden className={`grid shrink-0 place-items-center rounded-full ${box} ${color}`}>
      <Icon className={icon} />
    </span>
  );
}
