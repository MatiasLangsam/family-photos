import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { initBackend } from "./api";
import "./styles.css";

initBackend().then(() => {
  ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
    <React.StrictMode>
      <App />
    </React.StrictMode>,
  );
});
