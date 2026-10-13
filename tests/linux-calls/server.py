#!/usr/bin/env python3
"""The smoke test's stand-in workspace (run.sh).

Serves page.html on 127.0.0.1, so http://localhost:PORT/ (the workspace) and
http://127.0.0.1:PORT/ (another origin) are the same server, and appends each
report the page sends to a file, one JSON object per line.

Usage: server.py PORT REPORTS_FILE
"""

import http.server
import json
import pathlib
import sys

PAGE = (pathlib.Path(__file__).parent / "page.html").read_bytes()
PORT, REPORTS = int(sys.argv[1]), sys.argv[2]


class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(PAGE)

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        try:
            report = json.loads(body)
        except ValueError:
            self.send_response(400)
            self.end_headers()
            return
        report["host"] = self.headers.get("Host")
        with open(REPORTS, "a", encoding="utf-8") as f:
            f.write(json.dumps(report) + "\n")
        self.send_response(204)
        self.end_headers()

    def log_message(self, *args):
        pass


http.server.ThreadingHTTPServer(("127.0.0.1", PORT), Handler).serve_forever()
