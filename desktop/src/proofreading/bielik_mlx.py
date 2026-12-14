"""Private, single-request MLX endpoint for the desktop proofreader."""

import hmac
import json
import sys
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

from mlx_lm import load, stream_generate
from mlx_lm.sample_utils import make_sampler


def main():
    directory, port, key = sys.argv[1:]
    model, tokenizer = load(directory)
    template = (Path(directory) / "chat_template.jinja").read_text(encoding="utf-8")
    sampler = make_sampler(temp=0.0)

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *_):
            pass

        def reply(self, body):
            data = json.dumps(body, ensure_ascii=False).encode("utf-8")
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def authorized(self):
            if hmac.compare_digest(self.headers.get("Authorization", "").encode(), f"Bearer {key}".encode()):
                return True
            self.send_error(401)
            return False

        def do_GET(self):
            if self.authorized():
                if self.path == "/health":
                    self.reply({"status": "ok"})
                else:
                    self.send_error(404)

        def do_POST(self):
            if not self.authorized():
                return
            if self.path != "/v1/chat/completions":
                self.send_error(404)
                return
            try:
                size = int(self.headers.get("Content-Length", "0"))
                if not 0 < size <= 16384:
                    self.send_error(413)
                    return
                request = json.loads(self.rfile.read(size))
                prompt = tokenizer.apply_chat_template(
                    request["messages"], chat_template=template, tokenize=True, return_dict=False,
                    add_generation_prompt=True,
                )
                parts, finish = [], None
                for step in stream_generate(
                    model, tokenizer, prompt, sampler=sampler,
                    max_tokens=min(240, max(1, int(request["max_tokens"]))),
                ):
                    parts.append(step.text)
                    finish = step.finish_reason
                self.reply({"choices": [{"message": {"content": "".join(parts)}, "finish_reason": finish}]})
            except (BrokenPipeError, ConnectionResetError):
                pass
            except Exception:
                self.send_error(500)

    with HTTPServer(("127.0.0.1", int(port)), Handler) as server:
        server.serve_forever()


if __name__ == "__main__":
    main()
