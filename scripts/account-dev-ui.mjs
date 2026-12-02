// Vite owns Vue/CSS/module HMR. The signed WebView keeps tauri://localhost:
// frontend HTTP stays on a private Unix socket; loopback carries HMR only.
import http from "node:http";
import { closeSync, writeSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";

const root = fileURLToPath(new URL("../", import.meta.url));
const hmrPort = 1421;
const frontendRoots = ["src", "public", "contracts", "node_modules", "index.html", "src-tauri/icons"];
const reloadEvent = "yijie:account-page-reload";

export function needsAccountReload(payload) {
  if (payload.type === "full-reload") return true;
  return payload.type === "update" && payload.updates.some(update => update.isWithinCircularImport ||
    [update.path, update.acceptedPath].some(url =>
      url?.split("?")[0] === "/src/pages/access/PersonalLoginApp.vue" && !url.includes("type=style")));
}

function listen(server, ...args) {
  return new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(...args, () => { server.off("error", reject); resolve(); });
  });
}

const close = server => server.listening ? new Promise(resolve => server.close(resolve)) : Promise.resolve();

async function main() {
  const [socketPath, readyFd] = process.argv.slice(2);
  const wsPath = "/" + path.basename(path.dirname(socketPath));
  const ended = new Promise(resolve => {
    process.stdin.once("end", resolve);
    process.stdin.resume();
  });
  let vite;
  const assets = http.createServer((request, response) => {
    // Editor-launch and debugging endpoints are not frontend assets.
    if (request.url?.startsWith("/__")) response.writeHead(404).end();
    else vite.middlewares(request, response);
  });
  const notifications = http.createServer((_request, response) => response.writeHead(404).end());
  try {
    vite = await createServer({
      root, configFile: path.join(root, "vite.config.ts"), envDir: false,
      cacheDir: "node_modules/.vite-account",
      server: {
        middlewareMode: true,
        forwardConsole: false,
        hmr: { overlay: false },
        ws: { server: assets, protocol: "ws", host: "127.0.0.1", clientPort: hmrPort, path: wsPath },
        fs: { strict: true, allow: frontendRoots.map(entry => path.join(root, entry)) },
        watch: { ignored: ["**/vite.config.ts", "**/pnpm-lock.yaml", "**/package.json", "**/.env*"] },
      },
      plugins: [{
        name: "yijie-account-page-reload",
        configureServer(server) {
          const hot = server.environments.client.hot;
          const send = hot.send.bind(hot);
          hot.send = (payload, ...args) => needsAccountReload(payload)
            ? send(reloadEvent, {})
            : send(payload, ...args);
        },
      }],
    });
    // This listener exposes no HTTP files. Only the WebView that loaded the
    // per-server Vite token over the private socket can join its update channel.
    notifications.on("upgrade", (request, socket, head) => {
      const expected = wsPath + "?token=" + vite.config.webSocketToken;
      if (request.url !== expected || !["tauri://localhost", "null"].includes(request.headers.origin)) {
        socket.end("HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n");
        return;
      }
      assets.emit("upgrade", request, socket, head);
    });
    await listen(notifications, hmrPort, "127.0.0.1");
    await listen(assets, socketPath);
    writeSync(Number(readyFd), "1");
    closeSync(Number(readyFd));
    await ended;
  } finally {
    // Close WebSockets before waiting for their owning HTTP listener.
    await vite?.close();
    await Promise.all([close(assets), close(notifications)]);
  }
}

if (path.resolve(process.argv[1] ?? "") === fileURLToPath(import.meta.url)) {
  main().catch(error => {
    console.error("账号前端开发服务未能运行：", error.message);
    process.exitCode = 1;
    process.stdin.unref();
  });
}
