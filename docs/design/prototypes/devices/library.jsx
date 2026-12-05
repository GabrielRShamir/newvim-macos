// NewVim start page components for the Devices prototype (job 0081).
// Each component mirrors a GPUI element the native build will use; colours are the
// NewVim Arcade theme tokens from docs/design/README.md.
import { createLibrary, defineComponent } from "@openuidev/react-lang";
import { createContext, useContext, useEffect, useLayoutEffect, useRef, useState } from "react";
import { z } from "zod/v4";

// Injected by build.mjs from assets/icons, so the prototype draws the app's own icons.
const ICONS = __ICONS__;
const reducedMotion = () => window.matchMedia("(prefers-reduced-motion: reduce)").matches;

function Icon({ name, label }) {
  return (
    <span
      className="icon"
      role={label ? "img" : undefined}
      aria-label={label}
      aria-hidden={label ? undefined : true}
      dangerouslySetInnerHTML={{ __html: ICONS[name] }}
    />
  );
}

// The window-level pieces the prototype acts out: the connection sheet and the toast.
const WindowCtx = createContext(null);

const deviceIcon = (os) => (os === "Linux" ? "server" : "screen");

// ─── Window ────────────────────────────────────────────────────────────────

const Window = defineComponent({
  name: "Window",
  description: "A NewVim window: title bar, the page, and a quiet status bar.",
  props: z.object({ title: z.string(), page: z.any() }),
  component: ({ props, renderNode }) => {
    const [sheet, setSheet] = useState(null);
    const [toast, setToast] = useState(null);
    useEffect(() => {
      if (!toast) return;
      const timer = setTimeout(() => setToast(null), 4200);
      return () => clearTimeout(timer);
    }, [toast]);
    return (
      <WindowCtx.Provider value={{ connect: setSheet, toast: setToast }}>
        <div className="window" role="application" aria-label={`${props.title} window`}>
          <div className="titlebar">
            <span className="lights" aria-hidden="true">
              <i /> <i /> <i />
            </span>
            <span className="window-title">{props.title}</span>
          </div>
          <div className="page">{renderNode(props.page)}</div>
          <div className="statusbar" />
          {sheet && (
            <ConnectSheet
              target={sheet}
              onClose={() => setSheet(null)}
              onDone={(message) => {
                setSheet(null);
                setToast(message);
              }}
            />
          )}
          {toast && (
            <div className="toast" role="status">
              <Icon name="check" />
              {toast}
            </div>
          )}
        </div>
      </WindowCtx.Provider>
    );
  },
});

// ─── Launcher ──────────────────────────────────────────────────────────────

// Not "Action": that name is reserved in OpenUI Lang.
const StartButton = defineComponent({
  name: "StartButton",
  description: "A start-page action button with its shortcut.",
  props: z.object({
    label: z.string(),
    icon: z.string(),
    shortcut: z.string(),
    primary: z.boolean(),
  }),
  component: ({ props }) => (
    <button className={props.primary ? "action primary" : "action"} title={props.shortcut}>
      <Icon name={props.icon} />
      <span className="label">{props.label}</span>
      <kbd>{props.shortcut}</kbd>
    </button>
  ),
});

const Recent = defineComponent({
  name: "Recent",
  description: "A recent local folder: name over its parent path, opened with ⌘ and its number.",
  props: z.object({ name: z.string(), parent: z.string(), number: z.number() }),
  component: ({ props }) => {
    const win = useContext(WindowCtx);
    return (
      <button
        className="row recent"
        onClick={() => win.toast(`Opened ${props.parent}/${props.name}`)}
      >
        <Icon name="folder" />
        <span className="two-line">
          <span className="name">{props.name}</span>
          <span className="path">{props.parent}</span>
        </span>
        <kbd>⌘{props.number}</kbd>
      </button>
    );
  },
});

const Recents = defineComponent({
  name: "Recents",
  description: "A column of recent local folders under a heading.",
  props: z.object({ heading: z.string(), items: z.array(Recent.ref) }),
  component: ({ props, renderNode }) => (
    <section className="column" aria-label={props.heading}>
      <h2>{props.heading}</h2>
      {props.items.length ? (
        <div className="rows">{renderNode(props.items)}</div>
      ) : (
        <p className="empty">Folders you open on this Mac appear here.</p>
      )}
    </section>
  ),
});

const Launcher = defineComponent({
  name: "Launcher",
  description: "The empty-window start page: actions, this Mac's recent folders, and devices.",
  props: z.object({
    title: z.string(),
    actions: z.array(StartButton.ref),
    local: Recents.ref,
    devices: z.any(),
  }),
  component: ({ props, renderNode }) => (
    <main className="launcher">
      <h1>{props.title}</h1>
      <div className="columns">
        <nav className="actions" aria-label="Start">
          {renderNode(props.actions)}
        </nav>
        {renderNode(props.local)}
        {renderNode(props.devices)}
      </div>
    </main>
  ),
});

// ─── Devices ───────────────────────────────────────────────────────────────

const Tailnet = defineComponent({
  name: "Tailnet",
  description:
    "Where devices come from. source: app | built-in | none. state: running | needs-login | stopped | missing.",
  props: z.object({ source: z.string(), state: z.string(), account: z.string() }),
  component: () => null, // Data for Devices; it draws the status line itself.
});

const RemoteFolder = defineComponent({
  name: "RemoteFolder",
  description: "A folder opened before on another device; remembered locally, no network needed.",
  props: z.object({ device: z.string(), path: z.string(), when: z.string() }),
  component: () => null, // Data for Devices.
});

const Device = defineComponent({
  name: "Device",
  description:
    "A tailnet device. reach: tailscale-ssh | ssh | none. wakesAfter: ms after asking until it comes online (0 = as given).",
  props: z.object({
    name: z.string(),
    os: z.string(),
    reach: z.string(),
    online: z.boolean(),
    wakesAfter: z.number(),
  }),
  component: () => null, // Data for Devices.
});

const STATUS = {
  idle: { dot: "idle", text: "Not checked yet" },
  asking: { dot: "busy", text: "Asking Tailscale…" },
  running: { dot: "ok" },
  "needs-login": { dot: "warn", text: "Built-in Tailscale · needs sign-in" },
  waiting: { dot: "busy", text: "Waiting for you to sign in…" },
  stopped: { dot: "warn", text: "Tailscale is not running" },
  starting: { dot: "busy", text: "Starting Tailscale…" },
  missing: { dot: "off", text: "Tailscale is not installed" },
};

const Devices = defineComponent({
  name: "Devices",
  description: "The Devices column: tailnet status, remembered remote folders, live device list.",
  props: z.object({
    tailnet: Tailnet.ref,
    remembered: z.array(RemoteFolder.ref),
    fleet: z.array(Device.ref),
  }),
  component: ({ props }) => {
    const tailnet = props.tailnet.props;
    const remembered = props.remembered.map((node) => node.props);
    const [phase, setPhase] = useState("idle");
    const [devices, setDevices] = useState(() => props.fleet.map((node) => ({ ...node.props })));
    const [fresh, setFresh] = useState(() => new Set());
    const [expanded, setExpanded] = useState(null);
    const [hint, setHint] = useState(null);
    const win = useContext(WindowCtx);
    const column = useRef(null);
    const source = tailnet.source === "built-in" ? "Built-in Tailscale" : "Tailscale app";

    const show = () => {
      if (phase !== "idle" && phase !== "missing") return;
      setPhase("asking");
      setTimeout(() => setPhase(tailnet.state), 700);
    };
    // ⌘⇧D shows devices from anywhere on the page, as the native binding will.
    useEffect(() => {
      const onKey = (event) => {
        if (event.metaKey && event.shiftKey && event.key.toLowerCase() === "d") {
          event.preventDefault();
          show();
        }
      };
      window.addEventListener("keydown", onKey);
      return () => window.removeEventListener("keydown", onKey);
    });
    // Devices that wake up after the list is shown: the signature move.
    useEffect(() => {
      if (phase !== "running") return;
      const timers = devices
        .filter((device) => device.wakesAfter > 0 && !device.online)
        .map((device) =>
          setTimeout(() => {
            setDevices((all) =>
              all.map((d) => (d.name === device.name ? { ...d, online: true } : d)),
            );
            setFresh((names) => new Set(names).add(device.name));
          }, device.wakesAfter),
        );
      return () => timers.forEach(clearTimeout);
    }, [phase]);

    const seen = (name) =>
      fresh.has(name) &&
      setFresh((names) => {
        const next = new Set(names);
        next.delete(name);
        return next;
      });
    const open = (device, path) => {
      const target = devices.find((d) => d.name === device);
      if (phase === "running" && target && !target.online) {
        setHint(`${device} is offline. Wake it, then try again.`);
        return;
      }
      setHint(null);
      win.connect({ device, path, reach: target?.reach ?? "tailscale-ssh" });
    };
    // Up and down arrows move between rows, like the native list.
    const onKeyDown = (event) => {
      if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
      const rows = [...column.current.querySelectorAll("[data-row]")];
      const at = rows.indexOf(document.activeElement);
      const next = rows[at + (event.key === "ArrowDown" ? 1 : -1)];
      if (next) {
        event.preventDefault();
        next.focus();
      }
    };

    const status = STATUS[phase] ?? STATUS.idle;
    const online = devices.filter((d) => d.online).length;
    const statusText =
      phase === "running"
        ? `${source} · ${online} of ${devices.length} online`
        : status.text;

    return (
      <section className="column devices" aria-label="Devices" ref={column} onKeyDown={onKeyDown}>
        <h2>Devices</h2>
        <p className="status" role="status">
          <span className={`dot ${status.dot}`} aria-hidden="true" />
          {statusText}
        </p>

        {phase === "idle" && (
          <>
            {remembered.length > 0 ? (
              <RememberedList folders={remembered} devices={devices} onOpen={open} />
            ) : (
              <p className="empty">Open a folder on another of your devices and it is listed here.</p>
            )}
            <button className="action ask" data-row onClick={show}>
              <Icon name="screen" />
              <span className="label">Show Devices</span>
              <kbd>⌘⇧D</kbd>
            </button>
            <p className="note">NewVim asks Tailscale only when you do.</p>
          </>
        )}

        {phase === "needs-login" && (
          <Explain
            text="NewVim's built-in Tailscale is not signed in to your tailnet yet."
            button="Sign In…"
            onClick={() => {
              setPhase("waiting");
              setTimeout(() => setPhase("running"), 2600);
            }}
          />
        )}
        {phase === "waiting" && (
          <Explain text="Finish signing in on the page that opened in your browser. This list fills in by itself." />
        )}
        {phase === "stopped" && (
          <Explain
            text="Tailscale is installed but switched off."
            button="Start Tailscale"
            onClick={() => {
              setPhase("starting");
              setTimeout(() => setPhase("running"), 1300);
            }}
          />
        )}
        {phase === "missing" && (
          <Explain
            text="Install Tailscale and sign in, then show devices again. NewVim builds with Tailscale built in skip this step."
            button="Get Tailscale"
            external
            onClick={() => setHint("Opens tailscale.com/download in your browser.")}
          />
        )}

        {phase === "running" && (
          <DeviceList
            devices={devices}
            remembered={remembered}
            fresh={fresh}
            expanded={expanded}
            onSeen={seen}
            onToggle={(name) => setExpanded(expanded === name ? null : name)}
            onOpen={open}
          />
        )}

        {hint && (
          <p className="hint" role="alert">
            {hint}
          </p>
        )}
      </section>
    );
  },
});

function Explain({ text, button, onClick, external }) {
  return (
    <div className="explain">
      <p>{text}</p>
      {button && (
        <button className="action primary" data-row onClick={onClick} autoFocus>
          <span className="label">{button}</span>
          {external && <Icon name="arrow_up_right" />}
        </button>
      )}
    </div>
  );
}

function RememberedList({ folders, devices, onOpen }) {
  const osOf = (name) => devices.find((device) => device.name === name)?.os;
  const byDevice = Object.groupBy(folders, (folder) => folder.device);
  return Object.entries(byDevice).map(([device, list]) => (
    <div className="group" key={device}>
      <h3>
        <Icon name={deviceIcon(osOf(device))} />
        {device}
      </h3>
      {list.map((folder) => (
        <button
          key={folder.path}
          className="row folder"
          data-row
          onClick={() => onOpen(device, folder.path)}
          title={`Open ${folder.path} on ${device} in a new window`}
        >
          <span className="path mono">{folder.path}</span>
          <span className="when">{folder.when}</span>
        </button>
      ))}
    </div>
  ));
}

const REACH = { "tailscale-ssh": "Tailscale SSH", ssh: "regular SSH", none: "no SSH" };

function DeviceList({ devices, remembered, fresh, expanded, onSeen, onToggle, onOpen }) {
  // Online first, then by name: the order Tailscale's status is shown in everywhere.
  const sorted = [...devices].sort(
    (a, b) => Number(b.online) - Number(a.online) || a.name.localeCompare(b.name),
  );
  const rows = useRef(new Map());
  const last = useRef(new Map());
  useLayoutEffect(() => {
    for (const [name, element] of rows.current) {
      if (!element) continue;
      const top = element.getBoundingClientRect().top;
      const before = last.current.get(name);
      if (before !== undefined && before !== top && !reducedMotion()) {
        element.animate(
          [{ transform: `translateY(${before - top}px)` }, { transform: "none" }],
          { duration: 520, easing: "cubic-bezier(0.16, 1, 0.3, 1)" },
        );
      }
      last.current.set(name, top);
    }
  });

  return (
    <ul className="device-list">
      {sorted.map((device) => {
        const isFresh = fresh.has(device.name);
        const open = expanded === device.name;
        const folders = remembered.filter((folder) => folder.device === device.name);
        const canOpen = device.online && device.reach !== "none";
        return (
          <li key={device.name} ref={(element) => rows.current.set(device.name, element)}>
            <button
              className={`row device${isFresh ? " fresh" : ""}${device.online ? "" : " offline"}`}
              data-row
              aria-expanded={canOpen ? open : undefined}
              onFocus={() => onSeen(device.name)}
              onMouseEnter={() => onSeen(device.name)}
              onClick={() => (canOpen ? onToggle(device.name) : onOpen(device.name, "~"))}
            >
              <span className={`dot ${device.online ? (isFresh ? "fresh" : "ok") : "off"}`} />
              <Icon name={deviceIcon(device.os)} />
              <span className="name">{device.name}</span>
              <span className="os">{device.os}</span>
              <span className="reach">
                {device.online ? (isFresh ? "just came online" : REACH[device.reach]) : "offline"}
              </span>
              {canOpen && <Icon name={open ? "chevron_down" : "chevron_right"} />}
            </button>
            {open && (
              <div className="device-folders">
                {folders.map((folder) => (
                  <button
                    key={folder.path}
                    className="row folder"
                    data-row
                    onClick={() => onOpen(device.name, folder.path)}
                  >
                    <span className="path mono">{folder.path}</span>
                    <span className="when">{folder.when}</span>
                  </button>
                ))}
                <AddressLine device={device.name} onOpen={onOpen} />
              </div>
            )}
          </li>
        );
      })}
    </ul>
  );
}

// The editable `user@device:folder` line from ADR 0005, inline instead of a dialog.
function AddressLine({ device, onOpen }) {
  const [value, setValue] = useState(`you@${device}:~`);
  return (
    <form
      className="address"
      onSubmit={(event) => {
        event.preventDefault();
        const folder = value.split(":").slice(1).join(":") || "~";
        onOpen(device, folder);
      }}
    >
      <label htmlFor={`address-${device}`}>Open another folder</label>
      <input
        id={`address-${device}`}
        className="mono"
        data-row
        value={value}
        spellCheck={false}
        onChange={(event) => setValue(event.target.value)}
      />
    </form>
  );
}

// ─── Connection sheet ──────────────────────────────────────────────────────

function ConnectSheet({ target, onClose, onDone }) {
  const needsPassword = target.reach === "ssh";
  const [step, setStep] = useState(needsPassword ? "password" : "connecting");
  useEffect(() => {
    const onKey = (event) => event.key === "Escape" && onClose();
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);
  useEffect(() => {
    if (step === "connecting") {
      const timer = setTimeout(() => setStep("server"), 1100);
      return () => clearTimeout(timer);
    }
    if (step === "server") {
      const timer = setTimeout(
        () => onDone(`Opened ${target.path} from ${target.device} in a new window`),
        1300,
      );
      return () => clearTimeout(timer);
    }
  }, [step]);
  return (
    <div className="scrim" onClick={onClose}>
      <div
        className="sheet"
        role="dialog"
        aria-modal="true"
        aria-labelledby="sheet-title"
        onClick={(event) => event.stopPropagation()}
      >
        <h2 id="sheet-title">Connecting to {target.device}</h2>
        <p className="mono target">{target.path}</p>
        {step === "password" ? (
          <form onSubmit={(event) => (event.preventDefault(), setStep("connecting"))}>
            <label htmlFor="password">you@{target.device}'s password</label>
            <input id="password" type="password" autoFocus />
            <p className="note">{target.device} uses regular SSH, so it asks for a password.</p>
          </form>
        ) : (
          <p className="progress" role="status">
            <span className="dot busy" />
            {step === "connecting" ? "Connecting over SSH…" : `Starting NewVim on ${target.device}…`}
          </p>
        )}
        <p className="note">Press Escape to stop.</p>
      </div>
    </div>
  );
}

export const devicesLibrary = createLibrary({
  root: "Window",
  components: [Window, Launcher, StartButton, Recents, Recent, Devices, Tailnet, RemoteFolder, Device],
});
