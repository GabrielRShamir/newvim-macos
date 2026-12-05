// Builds one self-contained HTML file: the bundle, the app's own fonts and icons inlined.
// Usage: npm install && npm run build  ->  ../../../../target/prototypes/devices.html
import { build } from "esbuild";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "../../../..");
const icon = (name) => readFileSync(join(root, "assets/icons", `${name}.svg`), "utf8");
const names = ["folder", "folder_open", "plus", "screen", "server", "chevron_right", "chevron_down", "arrow_up_right", "check"];
const icons = Object.fromEntries(names.map((name) => [name, icon(name)]));

const result = await build({
  entryPoints: [join(here, "main.jsx")],
  bundle: true,
  minify: true,
  write: false,
  format: "iife",
  target: "es2023",
  jsx: "automatic",
  loader: { ".oui": "text" },
  define: { __ICONS__: JSON.stringify(icons), "process.env.NODE_ENV": '"production"' },
});

const font = (family, file, weight) => {
  const data = readFileSync(join(root, "assets/fonts", file)).toString("base64");
  return `@font-face{font-family:"${family}";font-weight:${weight};src:url(data:font/ttf;base64,${data}) format("truetype");}`;
};
const fonts = [
  font("Plex", "ibm-plex-sans/IBMPlexSans-Regular.ttf", 400),
  font("Plex", "ibm-plex-sans/IBMPlexSans-SemiBold.ttf", 600),
  font("Lilex", "lilex/Lilex-Regular.ttf", 400),
].join("");

const html = `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>NewVim Devices</title>
<style>${fonts}${readFileSync(join(here, "style.css"), "utf8")}</style>
</head>
<body>
<div id="root"></div>
<script>${result.outputFiles[0].text.replaceAll("</script", "<\\/script")}</script>
</body>
</html>
`;
const out = join(root, "target/prototypes/devices.html");
mkdirSync(dirname(out), { recursive: true });
writeFileSync(out, html);
console.log(`${out} (${(html.length / 1024).toFixed(0)} KB)`);
