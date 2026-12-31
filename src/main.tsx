import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import { IS_VIEWER } from "./platform/bridge";
import "./viewer.css";

if (IS_VIEWER) document.documentElement.classList.add("viewer");

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
