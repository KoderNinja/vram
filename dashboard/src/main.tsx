import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { captureTokenFromHash } from "./services/api";
import "./styles.css";

captureTokenFromHash();
createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <App />
  </StrictMode>,
);
