"""Exercise a real external Go scanner with synthetic packages and loopback-only registries."""
import json
import os
from pathlib import Path
import shlex
import subprocess
import sys
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

requests = []


class Registry(BaseHTTPRequestHandler):
    def reply(self, data):
        payload = json.dumps(data).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    def do_GET(self):
        assert self.path == "/review-desk-test"
        self.reply({"dist-tags": {"latest": "1.0.2"},
                    "time": {"1.0.2": "2026-12-01T00:00:00Z"},
                    "versions": {v: {} for v in ("1.0.0", "1.0.1", "1.0.2")}})

    def do_POST(self):
        assert self.path == "/v1/query"
        query = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        assert query["package"]["name"] == "review-desk-test"
        requests.append(query["version"])
        self.reply({"vulns": [{"id": "DEMO-017", "summary": "Synthetic advisory",
                               "database_specific": {"severity": "critical"}}]
                    if query["version"] == "1.0.1" else []})


def exercise(cli, scanner):
    with tempfile.TemporaryDirectory() as scratch, ThreadingHTTPServer(("127.0.0.1", 0), Registry) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        url = f"http://127.0.0.1:{server.server_port}"
        work = Path(scratch)
        repo = work / "demo"
        repo.mkdir()
        wrapper = work / "scanner"
        wrapper.write_text(f"""#!/bin/sh
export DEADCHECK_NPM_REGISTRY_URL={url}
export DEADCHECK_OSV_URL={url}
export DEADCHECK_GO_PROXY_URL={url}
export DEADCHECK_PYPI_URL={url}
exec {shlex.quote(str(scanner))} "$@"
""")
        wrapper.chmod(0o700)
        env = dict(os.environ, REVIEW_DESK_DB=str(work / "reviews.db"),
                   REVIEW_DESK_DEADCHECK_BIN=str(wrapper), REVIEW_DESK_NO_USER_DEFAULTS="1")
        env.pop("REVIEW_DESK_ALLOW_NETWORK", None)

        def run(*args):
            return subprocess.check_output(args, cwd=repo, env=env, text=True)

        def lock(version):
            (repo / "package-lock.json").write_text(json.dumps({
                "lockfileVersion": 3,
                "packages": {"": {"dependencies": {"review-desk-test": "^1.0.0"}},
                             "node_modules/review-desk-test": {"version": version}}}))

        run("git", "init", "--quiet")
        (repo / ".review-desk.toml").write_text(
            "[review_policy]\nrequire_complete_coverage = true\nblock_new_critical_vulnerabilities = true\n")
        (repo / "package.json").write_text('{"name":"demo","dependencies":{"review-desk-test":"^1.0.0"}}')
        lock("1.0.0")
        run("git", "add", ".")
        run("git", "-c", "core.hooksPath=/dev/null", "-c", "user.name=Test", "-c",
            "user.email=review@example.invalid", "-c", "commit.gpgsign=false", "commit", "-qm", "base")
        lock("1.0.1")
        run(cli, "submit", "--title", "Test lockfile")
        assert not requests
        lock("1.0.2")
        first = json.loads(run(cli, "evidence", "run", "1", "--allow-network", "--json"))
        assert requests == ["1.0.1", "1.0.0"], (requests, first)
        assert first["approval"]["blocked"] and "DEMO-017" in first["approval"]["message"], first
        run(cli, "request-changes", "1", "Fix the synthetic advisory")
        run(cli, "submit", "--review", "1", "--allow-network")
        second = json.loads(run(cli, "evidence", "show", "1", "--json"))
        assert requests[-1] == "1.0.2" and not second["approval"]["blocked"], second
        run(cli, "approve", "1", "--round", "2")
        server.shutdown()
        print("PASS: offline submit, frozen lockfile replay, baseline comparison, blocked and fixed rounds")


if __name__ == "__main__":
    exercise(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve())
