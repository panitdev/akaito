import { useEffect, useState } from "react";
import { loaderDelay } from "./product/motion";
import { CircleAlert, LoaderCircle } from "lucide-react";

export function useDelayed(pending: boolean) {
  const [visible, setVisible] = useState(false);
  if (!pending && visible) setVisible(false);
  useEffect(() => {
    if (!pending) return;
    const timer = setTimeout(() => setVisible(true), loaderDelay);
    return () => clearTimeout(timer);
  }, [pending]);
  return visible && pending;
}
export function Loading({ children }: { children: string }) {
  if (!useDelayed(true)) return null;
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
      <CircleAlert size={16} className="shrink-0" aria-hidden />
      {children}
    </p>
  );
}
