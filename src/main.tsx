import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { applyReduceMotion, initialReduceMotion } from "./theme/motion";
import { installRipple } from "./theme/ripple";
import { applyTheme, initialTheme } from "./theme/themes";

// Antes del primer render: sin parpadeo del tema de serie ni animaciones no deseadas.
applyTheme(initialTheme());
applyReduceMotion(initialReduceMotion());
installRipple();

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
