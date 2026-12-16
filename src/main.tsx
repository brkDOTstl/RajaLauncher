/// <reference types="vite/client" />
import React from "react";
import ReactDOM from "react-dom/client";
import App from "./App";
import "./index.css";
import "./launcher.css";

// The desktop build only renders App. A dev profiler helps track extra route commits.
const view = import.meta.env.DEV
  ? <React.Profiler id="launcher" onRender={(id, phase, duration) =>
      console.debug(id, phase, duration.toFixed(1) + " ms")}><App /></React.Profiler>
  : <App />;

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    {view}
  </React.StrictMode>
);
