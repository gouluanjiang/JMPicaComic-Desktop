"""Private WireGuard endpoint and low-priority single-page scheduler (Linux)."""
import hmac
import http.client
import ipaddress
import json
import os
from pathlib import Path
import select
import shutil
import subprocess
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, HTTPServer

from replica import (Interrupted, compact, connect, daily, defer, dispatch, identifier,
                     next_job, pair_db, require, scan)


def private(address):
    ip = ipaddress.IPv4Address(address)
    return any(ip in ipaddress.ip_network(net) for net in ("10.0.0.0/8", "172.16.0.0/12", "192.168.0.0/16"))


def validate(config):
    require(private(config["bind"]) and private(config["client"]))
    require(config["bind"] != config["client"] and 1024 <= config["port"] <= 65535)
    require(identifier(config["accountKey"]) and identifier(config["token"]))
    require(0 <= config["dailyHour"] <= 23)
    if "stopAt" in config:
        require(type(config["stopAt"]) is int and config["stopAt"] > 0)
    require(config["barkHost"] in ("127.0.0.1", config["bind"]))
    require(1 <= config["barkPort"] <= 65535 and bool(config["barkKey"]))


class Endpoint(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass  # neither request details nor credentials belong in logs

    def do_POST(self):
        self.close_connection = True
        if not hmac.compare_digest(self.headers.get("Authorization", "").encode(),
                                   self.server.authorization):
            self.send_error(403)
            return
        try:
            length = int(self.headers["Content-Length"])
            require(0 < length <= 524288 and self.path.startswith("/v1/"))
            require(not self.headers.get("Transfer-Encoding"))
            body = json.loads(self.rfile.read(length))
            result = dispatch(self.server.db, self.path[4:], body)
            data = compact(result).encode()
        except Exception:
            self.send_error(409)
            return
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


class Server(HTTPServer):
    deadline = None
    directory = None

    def service_actions(self):
        if self.deadline is not None and time.time() >= self.deadline:
            raise SystemExit(0)

    def verify_request(self, request, client_address):
        request.settimeout(8)
        self.service_actions()
        return (client_address[0] == self.client_ip
                and (self.directory is None or healthy(self.directory)))

    def handle_error(self, request, client_address):
        pass


def healthy(path):
    # The shared slice and service limits remain effective even between checks.
    try:
        available = next(int(line.split()[1]) for line in Path("/proc/meminfo").read_text().splitlines()
                         if line.startswith("MemAvailable:"))
        return (available >= 160 * 1024 and os.getloadavg()[0] <= 1.0
                and shutil.disk_usage(path).free >= 2 * 1024**3)
    except (OSError, ValueError, StopIteration):
        return False


class Reader:
    def __init__(self, pair, sessions, directory):
        self.pair = pair
        self.directory = directory
        self.sessions = sessions
        self.process = None
        self.last = 0.0

    def close(self):
        if self.process is not None:
            process, self.process = self.process, None
            process.kill()
            process.wait()
            process.stdin.close()
            process.stdout.close()

    def __call__(self, policy, query, page):
        require("CI" not in os.environ and "GITHUB_ACTIONS" not in os.environ)
        time.sleep(max(0, self.last + 2 - time.monotonic()))
        if not healthy(self.directory):
            raise Interrupted
        if self.process is None:
            self.process = subprocess.Popen(
                [str(Path(__file__).with_name("private-monitor-page").resolve()), str(self.sessions)],
                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                env={"LANG": "C.UTF-8"}, bufsize=0)
        request = compact({"pair": self.pair, "policy": policy, "query": query, "page": page})
        data = memoryview((request + "\n").encode())
        deadline = time.monotonic() + 60
        self.last = time.monotonic()
        while data:
            if not select.select([], [self.process.stdin], [], max(0, deadline - time.monotonic()))[1]:
                raise TimeoutError
            data = data[os.write(self.process.stdin.fileno(), data[:4096]):]
        reply = bytearray()
        while True:
            if not select.select([self.process.stdout], [], [], max(0, deadline - time.monotonic()))[0]:
                raise TimeoutError
            chunk = os.read(self.process.stdout.fileno(), 65536)
            require(chunk and len(reply) + len(chunk) <= 2 * 1024**2)
            reply.extend(chunk)
            if chunk.endswith(b"\n"):
                return json.loads(reply)


def notify(config, count, failed):
    # The existing local Bark service handles APNs. No author, title or link.
    conn = http.client.HTTPConnection(config["barkHost"], config["barkPort"], timeout=8)
    try:
        data = compact({"device_key": config["barkKey"], "title": "作者更新",
                        "body": f"新增 {count} 部，待重试查询 {failed} 个。"}).encode()
        conn.request("POST", "/push", body=data, headers={"Content-Type": "application/json"})
        response = conn.getresponse()
        return response.status == 200 and json.loads(response.read(16384))["code"] == 200
    except Exception:
        return False
    finally:
        conn.close()


def worker(config, path, sessions):
    db = connect(path)
    reader = Reader(config["accountKey"], sessions, path.parent)
    reminder = 0
    while True:
        try:
            now = int(time.time())
            if not healthy(path.parent):
                reader.close()
                time.sleep(60)
                continue
            if now >= reminder:
                daily(db, now, config["dailyHour"], lambda n, f: notify(config, n, f))
                reminder = now + 300
            job = next_job(db, now)
            if job is None:
                if time.monotonic() - reader.last >= 180:
                    reader.close()
                time.sleep(10)
                continue
            try:
                scan(db, job, reader, lambda: healthy(path.parent))
            except Interrupted:
                reader.close()
                # A long query under repeated pressure must not starve shorter jobs.
                with db:
                    db.execute("""UPDATE jobs SET due=? WHERE source=? AND author=?
                                AND query=? AND epoch=?""", (int(time.time()) + 300,
                               job["source"], job["author"], job["query"], job["epoch"]))
                time.sleep(30)
            except Exception:
                reader.close()
                defer(db, job, int(time.time()))
        except Exception:
            reader.close()
            print("private scan paused", file=sys.stderr, flush=True)
            time.sleep(60)


def main():
    require("CI" not in os.environ and "GITHUB_ACTIONS" not in os.environ)
    os.umask(0o077)
    credentials = Path(os.environ["CREDENTIALS_DIRECTORY"])
    config = json.loads((credentials / "sync.json").read_bytes())
    validate(config)
    deadline = config.get("stopAt")
    if deadline is not None and time.time() >= deadline:
        return
    path = Path(os.environ["STATE_DIRECTORY"]) / "replica.db"
    with Server((config["bind"], config["port"]), Endpoint) as server:
        server.deadline = deadline
        server.directory = path.parent
        server.client_ip = config["client"]
        server.authorization = ("Bearer " + config["token"]).encode()
        server.db = connect(path)
        pair_db(server.db, config["accountKey"])
        threading.Thread(target=worker, args=(config, path, credentials / "sessions.json"),
                         daemon=True).start()
        server.serve_forever()


if __name__ == "__main__":
    try:
        main()
    except Exception:
        sys.exit("private monitor unavailable")
