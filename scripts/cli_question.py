"""Isolated Responses fixture for the real Codex Plan-mode question UI."""
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import threading


class QuestionHandler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        try:
            size = int(self.headers.get("Content-Length", "0"))
            if not 0 < size <= 2 << 20 or self.path != "/v1/responses":
                raise ValueError
            request = json.loads(self.rfile.read(size))
            last = request["input"][-1]
            if last.get("type") == "function_call_output" and last.get("call_id") == "call_question":
                expected = {"answers": {"q1": {"answers": ["Beta1"]}, "q2": {"answers": ["Alpha2"]}}}
                if json.loads(last["output"]) != expected or self.server.steps != ["asked"]:
                    raise ValueError
                self.server.steps.append("answered")
                self.reply(message("WB-ANSWERS-OK"))
            elif "Generate a concise" in str(last):
                # The CLI separately generates a title for a new thread.
                self.reply(message("Question fixture"))
            elif ("wb-local-question-fixture" in str(last)
                  and "request_user_input" in str(request.get("tools", []))
                  and not self.server.steps):
                self.server.steps.append("asked")
                questions = [
                    dict(id=f"q{n}", header=f"Choice {n}", question=f"WB-Q{n}-MARK",
                         options=[dict(label=f"Alpha{n}", description="First choice."),
                                  dict(label=f"Beta{n}", description="Second choice.")])
                    for n in (1, 2)
                ]
                self.reply(dict(type="function_call", name="request_user_input",
                                namespace="message_user", call_id="call_question",
                                arguments=json.dumps(dict(questions=questions)), id="fc_question"))
            else:
                raise ValueError
        except (KeyError, ValueError, TypeError, IndexError):
            self.server.steps.append("rejected")
            self.send_error(400)

    def reply(self, item):
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        response = dict(id="resp_fixture", object="response", model="gpt-5", status="in_progress", output=[])
        for event in [dict(type="response.created", response=response),
                      dict(type="response.output_item.done", output_index=0, item=item),
                      dict(type="response.completed", response=dict(response, status="completed", output=[item]))]:
            self.wfile.write(f"event: {event['type']}\ndata: {json.dumps(event)}\n\n".encode())


def message(text):
    return dict(type="message", role="assistant", id="msg_fixture", status="completed",
                content=[dict(type="output_text", text=text)])


@contextmanager
def provider():
    with HTTPServer(("127.0.0.1", 0), QuestionHandler) as server:
        server.steps = []
        worker = threading.Thread(target=server.serve_forever, daemon=True)
        worker.start()
        try:
            yield f"http://127.0.0.1:{server.server_port}"
        finally:
            server.shutdown()
            worker.join()
        if server.steps != ["asked", "answered"]:
            raise RuntimeError(f"Unexpected local CLI question sequence {server.steps}")
        print("CLI local question provider verified=2", flush=True)
