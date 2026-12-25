import { CircleAlert, LoaderCircle } from "lucide-react";

export function Loading({ children }: { children: string }) {
  return (
    <p role="status" className="flex items-center gap-2 text-muted-foreground">
      <LoaderCircle size={16} className="animate-spin" aria-hidden />
      {children}
    </p>
  );
}

export function Problem({ children }: { children: string }) {
  return (
    <p role="alert" className="flex items-start gap-2 text-destructive">
      <CircleAlert size={16} className="mt-0.5 shrink-0" aria-hidden />
      {children}
    </p>
  );
}
