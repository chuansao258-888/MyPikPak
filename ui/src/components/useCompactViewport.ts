import { useEffect, useState } from "react";

export function useCompactViewport() {
  const [compact, setCompact] = useState(() => typeof window !== "undefined" && window.innerWidth <= 1120);
  useEffect(() => {
    if (typeof window === "undefined" || typeof window.matchMedia !== "function") return;
    const query = window.matchMedia("(max-width: 1120px)");
    const update = () => setCompact(query.matches);
    update();
    query.addEventListener("change", update);
    return () => query.removeEventListener("change", update);
  }, []);
  return compact;
}
