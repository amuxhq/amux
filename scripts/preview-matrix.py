"""Open real frameworks' dev servers through a preview's tunnel, and say
which work.

`just preview-matrix [STARTER...]` serves a two-device test net (the desk
runs tunnels, the laptop previews it), runs `amux forward --socks` on the
laptop, and for each starter: scaffolds it at its pinned version (cached
under ~/.cache/amux/preview-matrix), starts its dev server on the desk,
and opens it through the proxy at a `.localhost` name twice: in Chromium
(js/preview-matrix/check.mjs), and in WebKit through the apps' own preview
component (apps/apple/Mac/PreviewMatrix, built on a Mac). Each gives its
own verdict.

Test hosts share this machine's loopback, so a page that asks for a
literal `localhost` would load without the tunnel. Both runners block and
record every such request, and every other request must appear in the
proxy's connection log; a starter passes only through the tunnel.

Checks: the page renders without console errors, a request reaches the
starter's backend where it has one, an edit shows without a reload (or
with one, for frameworks whose live reload reloads), no literal loopback
requests, and a cookie where the starter sets one. The table it prints,
with the toolchain each starter ran with and the config line it needed,
is the guide's.

Never in premerge: it needs every starter's toolchain and the network.
"""

from __future__ import annotations

import argparse
import http.client
import json
import os
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
from dataclasses import dataclass, field
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CACHE = Path.home() / ".cache/amux/preview-matrix"
CHECK = ROOT / "js/preview-matrix/check.mjs"


@dataclass
class Starter:
    name: str
    version: str
    # What the starter needs on PATH; a starter whose tools are missing is
    # reported as not run, never as failing.
    needs: list[str]
    # Commands run once in an empty folder to make the project.
    scaffold: list[str]
    # The dev server, with {port} for the port the page is opened at and
    # {backend} for a second free port, for starters whose frontend
    # proxies to a backend of its own.
    serve: str
    # The path the page is opened at.
    path: str = "/"
    # The source edit whose text should appear: a path below the project,
    # the text it holds and the text to put instead, which is looked for
    # on the page as it is.
    edit: tuple[str, str, str] | None = None
    # How the edit should show: "hot" without a reload, or "reloaded" for
    # frameworks whose live reload reloads the page.
    shows: str = "hot"
    # A path the page's origin answers from the starter's backend, and the
    # text the answer holds.
    fetch: tuple[str, str] | None = None
    cookie: bool = False
    # The configuration the starter needed to work, for the guide; empty
    # when it works as scaffolded.
    config: str = ""
    # Environment for scaffolding and the dev server, with {home} for the
    # starter's cached folder: package managers' homes go there, so nothing
    # lands in the user's home.
    env: dict[str, str] = field(default_factory=dict)
    # A command that must succeed for the starter to run, and what to say
    # when it does not: for a tool that is on PATH but too old.
    ready: tuple[str, str] | None = None


def environment(starter: Starter, home: Path) -> dict[str, str]:
    return {**os.environ, **{k: v.format(home=home) for k, v in starter.env.items()}}


def home_of(starter: Starter) -> Path:
    return CACHE / f"{slug(starter.name)}@{starter.version.replace('/', '-')}"


def vite(name: str, template: str, edit: tuple[str, str, str]) -> Starter:
    return Starter(
        name=name,
        version="create-vite@9.4.0",
        needs=["npm"],
        scaffold=[
            f"npm create -y vite@9.4.0 app -- --template {template} --no-interactive",
            "cd app && npm install --no-audit --no-fund",
        ],
        serve="cd app && npx vite --port {port} --strictPort",
        edit=edit,
    )


EDITED = "Edited through amux"
BACKEND = "hello from the backend"


def write(path: str, text: str) -> str:
    """A scaffold command that writes `text` to `path`."""
    return f"mkdir -p \"$(dirname '{path}')\" && cat > '{path}' <<'AMUX_EOF'\n{text.strip()}\nAMUX_EOF"


def vite_react(version: str = "9.4.0") -> list[str]:
    return [
        f"npm create -y vite@{version} app -- --template react --no-interactive",
        "cd app && npm install --no-audit --no-fund",
    ]


STARTERS: list[Starter] = [
    vite("Vite React", "react", ("app/src/App.jsx", "Get started", EDITED)),
    vite("Vite Vue", "vue", ("app/src/components/HelloWorld.vue", "Get started", EDITED)),
    vite("Vite Svelte", "svelte", ("app/src/App.svelte", "Get started", EDITED)),
    Starter(
        name="SvelteKit",
        version="sv@1.9.0",
        needs=["npm"],
        scaffold=[
            "npx -y sv@1.9.0 create app --template minimal --types ts --no-add-ons --install npm",
            write(
                "app/src/routes/api/hello/+server.ts",
                f"export function GET() {{ return new Response('{BACKEND}'); }}",
            ),
        ],
        serve="cd app && npx vite dev --port {port} --strictPort",
        edit=("app/src/routes/+page.svelte", "Welcome to SvelteKit", EDITED),
        fetch=("/api/hello", BACKEND),
    ),
    Starter(
        name="Nuxt",
        version="nuxi@4.1.1",
        needs=["npm"],
        scaffold=[
            "CI=1 npx -y nuxi@4.1.1 init app --template minimal --packageManager npm --no-gitInit",
            "cd app && perl -pi -e 's|<NuxtWelcome />|<h1>Hello from Nuxt</h1>|' app/app.vue",
            write(
                "app/server/api/hello.ts",
                f"export default defineEventHandler(() => '{BACKEND}')",
            ),
        ],
        serve="cd app && npx nuxt dev --port {port}",
        edit=("app/app/app.vue", "Hello from Nuxt", EDITED),
        fetch=("/api/hello", BACKEND),
        env={"NUXT_TELEMETRY_DISABLED": "1"},
    ),
    Starter(
        name="Astro",
        version="create-astro@5.3.3",
        needs=["npm"],
        scaffold=[
            "npm create -y astro@5.3.3 app -- --template minimal --install --no-git --skip-houston --no-ai --yes",
            "cd app && perl -pi -e 's|<h1>Astro</h1>|<h1>Hello from Astro</h1>|' src/pages/index.astro",
            write(
                "app/src/pages/api/hello.ts",
                f"export const GET = () => new Response('{BACKEND}');",
            ),
        ],
        # Astro backgrounds its dev server when it sees an agent run it;
        # --ignore-lock keeps it in the foreground, as in a terminal.
        serve="cd app && npx astro dev --port {port} --ignore-lock",
        edit=("app/src/pages/index.astro", "Hello from Astro", EDITED),
        shows="reloaded",
        fetch=("/api/hello", BACKEND),
        env={"ASTRO_TELEMETRY_DISABLED": "1"},
    ),
    Starter(
        name="React Router",
        version="create-react-router@8.5.4",
        needs=["npm"],
        scaffold=[
            "npx -y create-react-router@8.5.4 app --yes --no-git-init",
            write(
                "app/app/routes/api.hello.ts",
                f"export function loader() {{ return new Response('{BACKEND}'); }}",
            ),
            "cd app && perl -0pi -e 's/index\\(\"routes\\/home.tsx\"\\)/index(\"routes\\/home.tsx\"), route(\"api\\/hello\", \"routes\\/api.hello.ts\")/; s/import \\{ type RouteConfig, index \\}/import { type RouteConfig, index, route }/' app/routes.ts",
        ],
        serve="cd app && npx react-router dev --port {port} --strictPort",
        edit=("app/app/welcome/welcome.tsx", "What&apos;s next?", EDITED),
        fetch=("/api/hello", BACKEND),
    ),
    Starter(
        name="Vite + Mock Service Worker",
        version="create-vite@9.4.0 msw@3.0.10",
        needs=["npm"],
        scaffold=[
            *vite_react(),
            "cd app && npm install --no-audit --no-fund -D msw@3.0.10 && npx msw init public --save",
            write(
                "app/src/mocks.js",
                f"""
import {{ http, HttpResponse }} from 'msw'
import {{ setupWorker }} from 'msw/browser'

export const worker = setupWorker(http.get('/api/hello', () => HttpResponse.text('hello from the mock')))
""",
            ),
            "cd app && node -e \"const fs=require('fs');const f='src/main.jsx';"
            "fs.writeFileSync(f,\\\"const { worker } = await import('./mocks.js')\\\\nawait worker.start()\\\\n\\\"+fs.readFileSync(f,'utf8'))\"",
        ],
        serve="cd app && npx vite --port {port} --strictPort",
        edit=("app/src/App.jsx", "Get started", EDITED),
        fetch=("/api/hello", "hello from the mock"),
    ),
    Starter(
        name="Next.js",
        version="create-next-app@16.5.1",
        needs=["npm"],
        scaffold=[
            "npx -y create-next-app@16.5.1 app --yes --ts --app --no-tailwind --no-eslint --no-src-dir --use-npm --disable-git --no-agent-feedback",
            write(
                "app/app/api/hello/route.ts",
                f"export function GET() {{ return new Response('{BACKEND}'); }}",
            ),
        ],
        serve="cd app && npx next dev --port {port} --hostname localhost",
        edit=("app/app/page.tsx", "To get started", EDITED),
        fetch=("/api/hello", BACKEND),
        env={"NEXT_TELEMETRY_DISABLED": "1"},
    ),
    Starter(
        name="Angular",
        version="@angular/cli@22.3.1",
        needs=["npm"],
        scaffold=[
            "NG_CLI_ANALYTICS=false npx -y @angular/cli@22.3.1 new app --defaults --skip-git --ssr=false --package-manager npm --ai-config none",
        ],
        serve="cd app && npx ng serve --port {port}",
        edit=("app/src/app/app.html", "Congratulations!", EDITED),
        env={"NG_CLI_ANALYTICS": "false"},
    ),
    Starter(
        name="Storybook",
        version="storybook@11.0.4",
        needs=["npm"],
        scaffold=[
            *vite_react(),
            "cd app && npx -y storybook@11.0.4 init --yes --no-dev --disable-telemetry --package-manager npm --no-agent",
            "cd app && perl -0pi -e \"s/label: 'Button'/label: 'Hello from Storybook'/\" src/stories/Button.stories.js",
        ],
        serve="cd app && npx storybook dev --port {port} --ci --disable-telemetry",
        path="/?path=/story/example-button--primary",
        edit=("app/src/stories/Button.stories.js", "Hello from Storybook", EDITED),
        env={"STORYBOOK_DISABLE_TELEMETRY": "1"},
    ),
    Starter(
        name="Django",
        version="django==6.1.4",
        needs=["uv"],
        scaffold=[
            "mkdir site && cd site && uv run --with django==6.1.4 django-admin startproject mysite .",
            "cd site && perl -0pi -e 's/from django.urls import path/from django.http import HttpResponse\\nfrom django.urls import path/; "
            f"s/urlpatterns = \\[/urlpatterns = [\\n    path(\"api\\/hello\\/\", lambda request: HttpResponse(\"{BACKEND}\")),/' mysite/urls.py",
            "cd site && uv run --with django==6.1.4 python manage.py migrate",
        ],
        serve="cd site && uv run --with django==6.1.4 python manage.py runserver 127.0.0.1:{port}",
        path="/admin/login/",
        fetch=("/api/hello/", BACKEND),
        cookie=True,
    ),
    Starter(
        name="FastAPI + Vite",
        version="fastapi==0.166.0 create-vite@9.4.0",
        needs=["uv", "npm"],
        scaffold=[
            *vite_react(),
            write(
                "app/vite.config.js",
                """
import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'

export default defineConfig({
  plugins: [react()],
  server: { proxy: { '/api': `http://127.0.0.1:${process.env.API_PORT}` } },
})
""",
            ),
            write(
                "api.py",
                f"""
from fastapi import FastAPI
from fastapi.responses import PlainTextResponse

app = FastAPI()


@app.get("/api/hello", response_class=PlainTextResponse)
def hello():
    return "{BACKEND}"
""",
            ),
            "uv run --with fastapi==0.166.0 --with uvicorn==0.56.0 python -c 'import api'",
        ],
        serve="uv run --with fastapi==0.166.0 --with uvicorn==0.56.0 uvicorn api:app --host 127.0.0.1 --port {backend} & "
        "cd app && API_PORT={backend} npx vite --port {port} --strictPort",
        edit=("app/src/App.jsx", "Get started", EDITED),
        fetch=("/api/hello", BACKEND),
    ),
    Starter(
        name="Jupyter",
        version="jupyterlab==4.6.7",
        needs=["uv"],
        scaffold=["uv run --with jupyterlab==4.6.7 jupyter lab --version"],
        # Jupyter answers 403 to a Host other than `localhost` or a loopback
        # address unless remote access is allowed; it still listens only on
        # 127.0.0.1.
        serve="uv run --with jupyterlab==4.6.7 jupyter lab --no-browser --ip 127.0.0.1 --port {port} "
        "--IdentityProvider.token= --ServerApp.password= --ServerApp.allow_remote_access=True",
        path="/lab",
        fetch=("/api", "version"),
        cookie=True,
        config="jupyter lab --ServerApp.allow_remote_access=True",
    ),
    Starter(
        name="ASP.NET Core",
        version="dotnet-sdk@11.0.101 webapp",
        needs=["dotnet"],
        ready=("dotnet --version | grep -q '^11\\.'", "needs the .NET 11 SDK"),
        scaffold=[
            "dotnet new webapp -o app --framework net11.0",
            f"cd app && perl -0pi -e 's/app.Run\\(\\);/app.MapGet(\"\\/api\\/hello\", () => \"{BACKEND}\");\\n\\napp.Run();/' Program.cs",
            "cd app && dotnet build",
        ],
        serve="cd app && dotnet watch --non-interactive run --urls http://127.0.0.1:{port}",
        edit=("app/Pages/Index.cshtml", "Welcome", EDITED),
        # A Razor page's edit makes dotnet watch's own script reload it.
        shows="reloaded",
        fetch=("/api/hello", BACKEND),
        # dotnet watch's reload socket comes through the page's own address
        # from .NET 11, and refuses a page whose host it was not told of.
        # Earlier SDKs connect to localhost on ports of their own.
        env={
            "DOTNET_CLI_TELEMETRY_OPTOUT": "1",
            "DOTNET_NOLOGO": "1",
            "DOTNET_WATCH_AUTO_RELOAD_WS_ORIGINS": "asp-net-core-7c2e.localhost",
        },
        config="DOTNET_WATCH_AUTO_RELOAD_WS_ORIGINS=<the preview's name>",
    ),
    Starter(
        name="Hugo",
        version="hugo@v0.172.0",
        needs=["go"],
        scaffold=[
            "go run github.com/gohugoio/hugo@v0.172.0 new site app",
            # A home page as themes write one: the stylesheet by absURL.
            write(
                "app/layouts/home.html",
                """
<!doctype html>
<html>
<head>
  <title>{{ .Site.Title }}</title>
  <link rel="stylesheet" href="{{ "css/site.css" | absURL }}">
</head>
<body>
  <h1>Hello from Hugo</h1>
</body>
</html>
""",
            ),
            write("app/static/css/site.css", "h1 { color: rebeccapurple; }"),
        ],
        # The server sets baseURL to http://localhost:PORT/, so absURL and
        # permalinks name literal localhost; a root-relative baseURL keeps
        # them on the page's own name.
        serve="cd app && go run github.com/gohugoio/hugo@v0.172.0 server --bind 127.0.0.1 --port {port} "
        "--baseURL / --appendPort=false",
        edit=("app/layouts/home.html", "Hello from Hugo", EDITED),
        shows="reloaded",
        config="hugo server --baseURL / --appendPort=false",
    ),
    Starter(
        name="Rails",
        version="rails@8.1.4.1",
        needs=["ruby"],
        ready=(
            "ruby -e 'exit(Gem::Version.new(RUBY_VERSION) >= Gem::Version.new(\"3.2\"))'",
            "needs Ruby 3.2 or later (this machine's ruby is older)",
        ),
        scaffold=[
            "gem install rails -v 8.1.4.1 --no-document",
            "export PATH=$GEM_HOME/bin:$PATH && rails _8.1.4.1_ new app --skip-git --skip-docker --skip-kamal "
            "--skip-thruster --skip-ci --skip-test --skip-system-test --skip-brakeman --skip-rubocop",
        ],
        serve="cd app && export PATH=$GEM_HOME/bin:$PATH && bin/dev -p {port} -b 127.0.0.1",
        fetch=("/up", "green"),
        env={
            "GEM_HOME": "{home}/gems",
            "GEM_PATH": "{home}/gems",
            "GEM_SPEC_CACHE": "{home}/gem-specs",
            "BUNDLE_USER_HOME": "{home}/bundle",
        },
    ),
    Starter(
        name="Laravel",
        version="laravel/laravel@v13.11.0",
        needs=["php", "composer", "npm"],
        scaffold=[
            "composer create-project --no-interaction laravel/laravel:13.11.0 app",
            "cd app && npm install --no-audit --no-fund",
            f"cd app && printf \"\\nRoute::get('/api/hello', fn () => '{BACKEND}');\\n\" >> routes/web.php",
            # The plugin writes Vite's address into public/hot, and Blade's
            # @vite names it in every tag: the address Vite bound, [::1] or
            # 127.0.0.1, unless the HMR host names another.
            "cd app && perl -0pi -e \"s/    server: \\{\\n/    server: {\\n        hmr: { host: 'laravel-7c2e.localhost' },\\n/\" vite.config.js",
        ],
        # The page from `artisan serve`, its assets from Vite on a port of
        # their own, as `composer run dev` has them.
        serve="cd app && php artisan serve --host 127.0.0.1 --port {port} & "
        "cd app && npx vite --port {backend} --strictPort",
        edit=("app/resources/views/welcome.blade.php", "Let's get started", EDITED),
        shows="reloaded",
        fetch=("/api/hello", BACKEND),
        cookie=True,
        config="vite.config.js: server: { hmr: { host: '<the preview's name>' } }",
        env={"COMPOSER_HOME": "{home}/composer", "COMPOSER_CACHE_DIR": "{home}/composer-cache"},
    ),
    Starter(
        name="Phoenix LiveView",
        version="phx_new@1.8.18",
        needs=["mix"],
        scaffold=[
            "mix local.hex --force && mix local.rebar --force",
            "mix archive.install --force hex phx_new 1.8.18",
            "mix phx.new app --no-ecto --install",
            write(
                "app/lib/app_web/controllers/hello_controller.ex",
                f"""
defmodule AppWeb.HelloController do
  use AppWeb, :controller

  def index(conn, _params), do: text(conn, "{BACKEND}")
end
""",
            ),
            "cd app && perl -pi -e 's|^(\\s*)get \"/\", PageController, :home$|$1get \"/\", PageController, :home\\n"
            "$1get \"/api/hello\", HelloController, :index|' lib/app_web/router.ex",
            "cd app && mix compile",
        ],
        serve="cd app && PORT={port} mix phx.server",
        edit=("app/lib/app_web/controllers/page_html/home.html.heex", "Peace of mind", EDITED),
        shows="reloaded",
        fetch=("/api/hello", BACKEND),
        cookie=True,
        env={
            "MIX_HOME": "{home}/mix",
            "HEX_HOME": "{home}/hex",
            "REBAR_CACHE_DIR": "{home}/rebar-cache",
            "REBAR_GLOBAL_CONFIG_DIR": "{home}/rebar-config",
        },
    ),
]


def slug(name: str) -> str:
    return "".join(ch if ch.isalnum() else "-" for ch in name.lower()).strip("-")


def free_port() -> int:
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def listening(port: int) -> bool:
    for family, address in ((socket.AF_INET, "127.0.0.1"), (socket.AF_INET6, "::1")):
        try:
            with socket.socket(family) as sock:
                sock.settimeout(0.5)
                sock.connect((address, port))
                return True
        except OSError:
            continue
    return False


def answers(port: int, host: str, path: str) -> bool:
    """Whether the server answers the page with anything but a 5xx: some
    dev servers listen before they build, and answer 503 meanwhile."""
    for address in ("127.0.0.1", "::1"):
        connection = http.client.HTTPConnection(address, port, timeout=10)
        try:
            connection.request("GET", path, headers={"Host": host})
            return connection.getresponse().status < 500
        except OSError:
            continue
        finally:
            connection.close()
    return False


def built(target: str) -> str:
    return subprocess.run(
        [str(ROOT / "scripts/built"), target], check=True, capture_output=True, text=True
    ).stdout.strip()


class Net:
    """The served net and the laptop's SOCKS proxy to the desk."""

    def __init__(self, work: Path) -> None:
        topology = work / "topology.json"
        topology.write_text(
            json.dumps(
                {
                    "hosts": [
                        {"name": "desk", "lan": True, "experiments": ["workspaces", "tunnels"]},
                        {"name": "laptop", "lan": True},
                    ],
                    "links": [{"a": "desk", "b": "laptop"}],
                }
            )
        )
        testnet = built("//crates/testnet:testnet-bin")
        # The daemons and fakes the net starts, `amux` among them.
        binaries = built("//crates/provider-fakes:binaries")
        amux = str(Path(binaries) / "amux")
        self.serve = subprocess.Popen(
            [testnet, "serve", str(topology)],
            env={**os.environ, "TESTNET_BINARIES": binaries},
            stdout=subprocess.PIPE,
            stderr=open(work / "serve.log", "w"),
            text=True,
            start_new_session=True,
        )
        ready = json.loads(self.serve.stdout.readline())
        laptop = next(host for host in ready["hosts"] if host["name"] == "laptop")
        self.log = work / "socks.log"
        env = {k: v for k, v in os.environ.items() if k != "AMUX_CONFIG"}
        self.socks = subprocess.Popen(
            [amux, "--config", laptop["config"], "forward", "desk", "--socks"],
            stdout=subprocess.PIPE,
            stderr=open(self.log, "w"),
            text=True,
            env=env,
            start_new_session=True,
        )
        said = self.socks.stdout.readline()
        self.port = int(said.rsplit(":", 1)[1])

    def opened(self) -> set[str]:
        return {
            line.split(" ", 1)[1].strip()
            for line in self.log.read_text().splitlines()
            if line.startswith("opened ")
        }

    def close(self) -> None:
        for process in (self.socks, self.serve):
            try:
                os.killpg(process.pid, signal.SIGTERM)
            except ProcessLookupError:
                pass
            process.wait(timeout=30)


def stop(server: subprocess.Popen) -> None:
    """Stops the dev server's whole process group, killing what outlives a
    polite request: `dotnet watch` leaves its watcher running after one."""

    def alive() -> bool:
        # Reaped first: macOS answers EPERM for a group whose leader is a
        # zombie.
        server.poll()
        try:
            os.killpg(server.pid, 0)
            return True
        except ProcessLookupError:
            return False
        except PermissionError:
            return True

    for sig in (signal.SIGTERM, signal.SIGKILL):
        if not alive():
            break
        try:
            os.killpg(server.pid, sig)
        except (ProcessLookupError, PermissionError):
            pass
        deadline = time.monotonic() + 15
        while alive() and time.monotonic() < deadline:
            time.sleep(0.2)
    server.wait(timeout=30)


def scaffolded(starter: Starter, log) -> Path:
    home = home_of(starter)
    if (home / ".made").exists():
        return home
    shutil.rmtree(home, ignore_errors=True)
    home.mkdir(parents=True)
    for command in starter.scaffold:
        subprocess.run(
            command,
            shell=True,
            cwd=home,
            env=environment(starter, home),
            check=True,
            stdout=log,
            stderr=log,
            timeout=1800,
        )
    (home / ".made").write_text("")
    return home


def not_run(why: str) -> dict:
    return {runner: {"result": "not run", "why": why} for runner in RUNNERS}


def toolchain(starter: Starter) -> str:
    """The versions of the tools the starter ran with, as they say them."""
    said = []
    for tool in starter.needs:
        if shutil.which(tool) is None:
            continue
        asked = [tool, "version"] if tool == "go" else [tool, "--version"]
        try:
            out = subprocess.run(asked, capture_output=True, text=True, timeout=60).stdout
        except subprocess.SubprocessError:
            continue
        lines = [line.strip() for line in out.splitlines() if line.strip()]
        if not lines:
            continue
        # `mix --version` names Erlang first and Mix last.
        line = next((line for line in lines if tool.lower() in line.lower()), lines[-1])
        said.append(line if tool.lower() in line.lower() else f"{tool} {line}")
    return "; ".join(said)


def judge(starter: Starter, report: dict, net: Net) -> dict:
    unproxied = sorted(set(report["proxied"]) - net.opened())
    problems = []
    if report["error"]:
        problems.append(report["error"])
    if not report["loaded"] or (report["status"] or 500) >= 400:
        problems.append(f"page answered {report['status']}")
    if report["consoleErrors"]:
        problems.append(f"console: {report['consoleErrors'][0][:160]}")
    if report["literal"]:
        problems.append(f"asked for literal loopback: {report['literal'][0]}")
    if unproxied:
        problems.append(f"not through the tunnel: {', '.join(unproxied)}")
    if starter.edit and report["hmr"] not in ("hot", starter.shows):
        problems.append(f"edit showed: {report['hmr']}")
    if starter.fetch:
        fetched = report["fetched"] or {}
        if fetched.get("status") != 200 or starter.fetch[1] not in fetched.get("body", ""):
            problems.append(f"backend answered {fetched}")
    if starter.cookie and not report["cookies"]:
        problems.append("no cookie set")
    return {
        "result": "works" if not problems else "fails",
        "why": "; ".join(problems),
        "report": report,
    }


def run(starter: Starter, net: Net, work: Path, runners: dict[str, list[str] | str]) -> dict:
    """Each runner's verdict on the starter: a command to check with, or
    why that runner cannot run here."""
    missing = [tool for tool in starter.needs if shutil.which(tool) is None]
    if missing:
        return not_run(f"needs {', '.join(missing)}")
    if starter.ready:
        command, why = starter.ready
        if subprocess.run(command, shell=True, capture_output=True).returncode != 0:
            return not_run(why)
    log = open(work / f"{slug(starter.name)}.log", "w")
    try:
        home = scaffolded(starter, log)
    except subprocess.SubprocessError as error:
        return not_run(f"scaffolding failed: {error}")
    port, backend = free_port(), free_port()
    while backend == port:
        backend = free_port()
    server = subprocess.Popen(
        starter.serve.format(port=port, backend=backend),
        shell=True,
        cwd=home,
        stdout=log,
        stderr=log,
        env=environment(starter, home),
        start_new_session=True,
    )
    verdicts = {}
    try:
        deadline = time.monotonic() + 180
        while not listening(port):
            if server.poll() is not None or time.monotonic() > deadline:
                return not_run("the dev server never listened")
            time.sleep(0.5)
        name = f"{slug(starter.name)}-7c2e.localhost"
        while not answers(port, f"{name}:{port}", starter.path) and time.monotonic() < deadline:
            time.sleep(1)
        job = {"proxy": net.port, "url": f"http://{name}:{port}{starter.path}"}
        if starter.edit:
            path, before, after = starter.edit
            job["edit"] = {"file": str(home / path), "from": before, "to": after, "expect": after}
        if starter.fetch:
            job["fetch"] = {"path": starter.fetch[0]}
        for runner, command in runners.items():
            if isinstance(command, str):
                verdicts[runner] = {"result": "not run", "why": command}
                continue
            log.flush()
            checked = subprocess.run(
                [*command, json.dumps(job)],
                stdout=subprocess.PIPE,
                stderr=log,
                text=True,
                timeout=300,
                cwd=ROOT / "js",
            )
            lines = checked.stdout.strip().splitlines()
            if not lines:
                verdicts[runner] = {"result": "fails", "why": f"the {runner} runner said nothing"}
                continue
            verdicts[runner] = judge(starter, json.loads(lines[-1]), net)
    finally:
        stop(server)
    return verdicts


def runners() -> dict[str, list[str] | str]:
    """Chrome through Playwright, and WebKit through the apps' own preview
    component, where this machine builds it (a Mac)."""
    found: dict[str, list[str] | str] = {"chrome": ["node", str(CHECK)]}
    if sys.platform != "darwin":
        found["webkit"] = "the WebKit runner is built on a Mac only"
        return found
    try:
        found["webkit"] = [built("//apps/apple:PreviewMatrix")]
    except subprocess.CalledProcessError:
        found["webkit"] = "the WebKit runner did not build (scripts/built //apps/apple:PreviewMatrix)"
    return found


RUNNERS = ["chrome", "webkit"]


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("starters", nargs="*", help="names to run (all by default)")
    parser.add_argument("--out", type=Path, default=ROOT / "notes/tunnels/matrix")
    args = parser.parse_args()
    chosen = [
        starter
        for starter in STARTERS
        if not args.starters or any(want.lower() in starter.name.lower() for want in args.starters)
    ]
    args.out.mkdir(parents=True, exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix="preview-matrix-"))
    checkers = runners()
    net = Net(work)
    results = []
    try:
        for starter in chosen:
            print(f"{starter.name} ...", flush=True)
            verdicts = run(starter, net, work, checkers)
            for runner in RUNNERS:
                print(f"  {runner}: {verdicts[runner]['result']} {verdicts[runner]['why']}", flush=True)
            results.append((starter, toolchain(starter), verdicts))
    finally:
        net.close()

    def cell(verdict: dict) -> str:
        return verdict["result"] + (f": {verdict['why']}" if verdict["why"] else "")

    rows = [
        "| Starter | Version | Toolchain | Chrome | WebKit | Config needed |",
        "| --- | --- | --- | --- | --- | --- |",
    ]
    for starter, tools, verdicts in results:
        rows.append(
            f"| {starter.name} | {starter.version} | {tools or 'none found'} | {cell(verdicts['chrome'])} "
            f"| {cell(verdicts['webkit'])} | {starter.config or 'none'} |"
        )
    table = "\n".join(rows)
    (args.out / "RESULTS.md").write_text(table + "\n")
    (args.out / "results.json").write_text(
        json.dumps(
            [
                {"starter": s.name, "version": s.version, "toolchain": tools, **verdicts}
                for s, tools, verdicts in results
            ],
            indent=2,
        )
    )
    print(table)
    print(f"logs in {work}")
    failed = any(v["result"] == "fails" for _, _, verdicts in results for v in verdicts.values())
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
