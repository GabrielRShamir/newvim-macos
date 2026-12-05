// Host page: picks a scenario (one hand-written OpenUI Lang screen) and renders it.
import { Renderer } from "@openuidev/react-lang";
import { useState } from "react";
import { createRoot } from "react-dom/client";
import { devicesLibrary } from "./library.jsx";
import tailscaleApp from "./scenarios/1-tailscale-app.oui";
import builtInSignIn from "./scenarios/2-built-in-sign-in.oui";
import stopped from "./scenarios/3-tailscale-stopped.oui";
import missing from "./scenarios/4-no-tailscale.oui";
import firstRun from "./scenarios/5-first-run.oui";

const SCENARIOS = [
  { label: "Tailscale app", lang: tailscaleApp },
  { label: "Built-in, signed out", lang: builtInSignIn },
  { label: "Tailscale stopped", lang: stopped },
  { label: "No Tailscale", lang: missing },
  { label: "First run", lang: firstRun },
];

function Prototype() {
  const [index, setIndex] = useState(0);
  const [run, setRun] = useState(0);
  return (
    <div className="stage">
      <header className="controls">
        <div className="scenario-picker" role="radiogroup" aria-label="State">
          {SCENARIOS.map((scenario, i) => (
            <button
              key={scenario.label}
              role="radio"
              aria-checked={i === index}
              onClick={() => (setIndex(i), setRun(run + 1))}
            >
              {scenario.label}
            </button>
          ))}
        </div>
        <button className="replay" onClick={() => setRun(run + 1)}>
          Replay
        </button>
      </header>
      <Renderer key={`${index}-${run}`} response={SCENARIOS[index].lang} library={devicesLibrary} />
      <footer className="legend">
        Press <kbd>⌘⇧D</kbd> or Show Devices. One device comes online a moment later: watch it move
        up. Arrow keys move between rows; Enter opens. Device names are sample data.
      </footer>
    </div>
  );
}

createRoot(document.getElementById("root")).render(<Prototype />);
