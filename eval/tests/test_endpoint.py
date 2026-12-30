"""Exercise the installed CLI protocol against a loopback-only chat fixture."""
import json
import os
from pathlib import Path
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import subprocess
import tempfile
import threading
import unittest

BIN = Path(__file__).resolve().parents[2] / "target/debug/codeparity"


class Chat(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def reply(self, status, data):
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        if status == 307:
            self.send_header("Location", "/forwarded")
        self.end_headers()
        self.wfile.write(json.dumps(data).encode())

    def do_GET(self):
        self.server.calls.append((self.path, self.headers.get("Authorization"), None))
        self.reply(200, {"data": [{"id": name} for name in self.server.models]})

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.server.calls.append((self.path, self.headers.get("Authorization"), body))
        if self.server.redirect:
            return self.reply(307, {})
        if self.server.plain and "response_format" in body:
            return self.reply(422, {})
        answer = dict(label="unknown", code_line="none", input="", actual="", expected="",
                      reason="Insufficient evidence")
        if self.server.invalid:
            answer.update(code_line="99999", label="agrees")
        self.reply(200, {"choices": [{"message": {"content": json.dumps(answer)}}]})


class LocalEndpoint(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.repo = Path(temp.name) / "repo"
        self.repo.mkdir()
        (self.repo / "sample.py").write_text(
            'def ok(count):\n    """Return true when count is at least 10."""\n    return count > 10\n')
        self.server = server = ThreadingHTTPServer(("127.0.0.1", 0), Chat)
        server.calls = []
        server.models = ["embed-v1", "example:cloud", "chat-local"]
        server.invalid = server.plain = server.redirect = False
        threading.Thread(target=server.serve_forever, args=(0.05,), daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        self.base = f"http://localhost:{server.server_port}/v1/"
        self.env = dict(os.environ, CODEPARITY_ENDPOINT=self.base, CODEPARITY_API_KEY="fixture-key",
                        CODEPARITY_HOME=str(Path(temp.name) / "home"))
        self.env.pop("CODEPARITY_MODEL", None)

    def run_cli(self, *args, stdin=None):
        proc = subprocess.run([BIN, *args], env=self.env, input=stdin, text=True,
                              check=True, capture_output=True, timeout=15)
        self.assertNotIn("fixture-key", proc.stdout + proc.stderr)
        return proc.stdout

    def review(self, *args):
        return json.loads(self.run_cli("review", self.repo, "--format", "json", "--offline", *args))["analysis"]

    def test_discovery_auth_cache_and_model_override(self):
        self.assertEqual(json.loads(self.run_cli("doctor"))["selected"], "chat-local")
        result = self.review("--all")
        self.assertEqual(result["newly_reviewed"], 1, result)
        self.assertEqual(result["device"], "endpoint")
        self.assertEqual(result["assessments"][0]["model"], "chat-local")
        path, key, body = self.server.calls[-1]
        self.assertEqual(path, "/v1/chat/completions")
        self.assertEqual(key, "Bearer fixture-key")
        self.assertEqual(self.server.calls[0], ("/v1/models", key, None))
        self.assertEqual(body["model"], "chat-local")
        self.assertFalse(body["stream"])
        self.assertEqual(body["response_format"]["type"], "json_schema")
        schema = body["response_format"]["json_schema"]["schema"]
        self.assertEqual(list(schema["properties"]), schema["required"])
        self.assertLess(schema["required"].index("label"), schema["required"].index("actual"))
        self.assertEqual(schema["properties"]["input"]["maxLength"], 128)
        self.assertIn("count", body["messages"][1]["content"])
        self.server.calls.clear()
        self.assertEqual(self.review("--endpoint", self.base, "--model", "chat-local")["cache_hits"], 1)
        self.assertFalse(self.server.calls)
        self.env["CODEPARITY_MODEL"] = "another"
        self.assertEqual(self.review()["newly_reviewed"], 1)
        self.assertEqual(self.server.calls[-1][2]["model"], "another")
        self.assertEqual(self.review("--model", "chat-local")["cache_hits"], 1)

    def test_endpoint_identity_and_summary(self):
        self.assertEqual(self.review("--model", "chat")["newly_reviewed"], 1)
        with ThreadingHTTPServer(("127.0.0.1", 0), Chat) as other:
            other.calls = []
            other.invalid = other.plain = other.redirect = False
            threading.Thread(target=other.serve_forever, args=(0.05,), daemon=True).start()
            try:
                url = f"http://127.0.0.1:{other.server_port}/v1"
                text = self.run_cli("review", self.repo, "--endpoint", url, "--model", "chat")
                self.assertIn(f"chat · {url}", text)
                self.assertEqual(len(other.calls), 1)
            finally:
                other.shutdown()

    def test_plain_chat_validation_and_redirect(self):
        self.server.plain = self.server.invalid = True
        result = self.review("--model", "chat")
        self.assertEqual(result["rejected"], 1)
        self.assertEqual(result["reviewed"], 0)
        self.assertEqual([body.get("response_format", {}).get("type") for _, _, body in self.server.calls],
                         ["json_schema", "json_object", None])
        self.server.invalid = False
        self.assertEqual(self.review("--model", "chat")["newly_reviewed"], 1)
        self.server.redirect = True
        self.assertEqual(self.review("--model", "redirect")["status"], "unavailable")
        self.assertNotIn("/forwarded", [p for p, _, _ in self.server.calls])
        self.server.models = []
        self.assertEqual(self.review()["status"], "unavailable")

    def test_static_and_cpu_bypass_endpoint(self):
        self.run_cli("scan", self.repo, "--format", "json")
        self.assertEqual(json.loads(self.run_cli("doctor", "--cpu"))["device"], "cpu")
        self.assertEqual(self.review("--cpu", "--memory-mib", "0")["device"], "cpu")
        self.assertFalse(self.server.calls)

    def test_mcp_uses_launch_configuration(self):
        calls = [dict(id=0, method="initialize", params={}),
                 dict(id=1, method="tools/call", params=dict(name="model_status", arguments={})),
                 dict(id=2, method="tools/call", params=dict(name="review_repository", arguments={}))]
        out = self.run_cli("mcp", "--root", self.repo, "--endpoint", self.base, "--offline",
                           stdin="".join(json.dumps(dict(jsonrpc="2.0", **c))+"\n" for c in calls))
        status, report = [json.loads(line)["result"]["structuredContent"] for line in out.splitlines()[1:]]
        self.assertEqual(status["selected"], "chat-local")
        self.assertEqual(report["analysis"]["reviewed"], 1)


if __name__ == "__main__":
    unittest.main()
