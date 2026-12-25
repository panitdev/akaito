import { MotionConfig } from "framer-motion";
import { createRoot } from "react-dom/client";
import { Auth } from "./auth";
import { language } from "./text";
import "./styles.css";

document.documentElement.lang = language;
const scheme = matchMedia("(prefers-color-scheme: dark)");
const syncTheme = () =>
  document.documentElement.classList.toggle("dark", scheme.matches);
syncTheme();
scheme.addEventListener("change", syncTheme);

createRoot(document.getElementById("root")!).render(
  <MotionConfig reducedMotion="user">
    <main className="auth">
      <Auth />
    </main>
  </MotionConfig>,
);
