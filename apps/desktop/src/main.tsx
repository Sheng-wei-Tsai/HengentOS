import React from "react";
import ReactDOM from "react-dom/client";
import { Setup } from "./Setup";
import { App } from "./App";
import "./styles.css";

ReactDOM.createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <Setup>{profile => <App profile={profile} />}</Setup>
  </React.StrictMode>,
);
