import asyncio
from http.server import BaseHTTPRequestHandler, HTTPServer
import os
import tempfile
import threading
import unittest
from unittest.mock import AsyncMock, patch

import httpx
import server


class _Response:
    async def aiter_bytes(self):
        yield b"feed"


class _LargeResponse:
    async def aiter_bytes(self):
        yield b"feed"


class _Stdin:
    def is_closing(self):
        return False

    def write(self, _chunk):
        return None

    async def drain(self):
        return None

    def close(self):
        return None


class _Pipe:
    def __init__(self, data=b"{}", chunks=1):
        self._chunks = [data] * chunks

    async def read(self, _limit=-1):
        return self._chunks.pop(0) if self._chunks else b""


class _SlowProcess:
    def __init__(self):
        self.stdin = _Stdin()
        self.stdout = _Pipe()
        self.stderr = _Pipe()
        self.returncode = None
        self.killed = False
        self.wait_calls = 0

    async def wait(self):
        self.wait_calls += 1
        if not self.killed:
            await asyncio.sleep(0.05)
        self.returncode = -9 if self.killed else 0
        return self.returncode

    def kill(self):
        self.killed = True


class ServerTests(unittest.IsolatedAsyncioTestCase):
    def test_default_download_capacity(self):
        if "GTFS_MAX_DOWNLOAD_BYTES" not in os.environ:
            self.assertEqual(server.MAX_DOWNLOAD_BYTES, 100 * 1024 * 1024)

    def test_tool_discovery_exposes_slash_routing_without_adding_a_new_tool(self):
        tools = server.mcp._tool_manager._tools

        self.assertEqual(
            set(tools), {"analyze_gtfs_file", "analyze_gtfs_url", "get_gtfs_rule"}
        )
        self.assertNotIn("gtfs", tools)
        self.assertIn("/gtfs", server.SERVER_INSTRUCTIONS)
        self.assertIn("/gtfs TRP_002", tools["get_gtfs_rule"].description)
        self.assertIn("uploaded GTFS Schedule ZIP", tools["analyze_gtfs_file"].description)
        self.assertIn("`/gtfs` followed by a URL", tools["analyze_gtfs_url"].description)

        file_schema = tools["analyze_gtfs_file"].parameters
        self.assertEqual(file_schema["properties"]["file"]["$ref"], "#/$defs/OpenAIFile")
        self.assertEqual(
            file_schema["$defs"]["OpenAIFile"]["required"], ["download_url", "file_id"]
        )

    def test_server_instructions_make_bare_command_a_request_for_input(self):
        self.assertIn("bare `/gtfs` must prompt", server.SERVER_INSTRUCTIONS)
        self.assertIn("Bu GTFS dosyasını analiz et", server.SERVER_INSTRUCTIONS)
        self.assertIn("`tr`, `en`, `ja`, and `fr`", server.SERVER_INSTRUCTIONS)
        self.assertIn("do not offer Spanish (`es`)", server.SERVER_INSTRUCTIONS)

    async def test_uploaded_file_routes_to_file_tool_path(self):
        with patch.object(server, "_allowed_url", return_value="203.0.113.10"), patch(
            "server._download_and_validate",
            new_callable=AsyncMock,
            return_value={"status": "ok"},
        ) as download:
            result = await server.analyze_gtfs_file(
                {"download_url": "https://files.example.test/feed.zip", "file_id": "file-1"},
                language="tr",
            )

        self.assertEqual(result, {"status": "ok"})
        download.assert_awaited_once_with("https://files.example.test/feed.zip", "tr")

    async def test_public_url_routes_to_url_tool_path(self):
        with patch(
            "server._download_and_validate",
            new_callable=AsyncMock,
            return_value={"status": "ok"},
        ) as download:
            result = await server.analyze_gtfs_url(
                "https://feeds.example.test/feed.zip", language="ja"
            )

        self.assertEqual(result, {"status": "ok"})
        download.assert_awaited_once_with(
            "https://feeds.example.test/feed.zip", "ja", "https://feeds.example.test/feed.zip"
        )

    async def test_openai_apps_challenge_returns_configured_token(self):
        with patch.dict(server.os.environ, {"OPENAI_APPS_CHALLENGE_TOKEN": "challenge-token"}):
            response = await server.openai_apps_challenge(None)

        self.assertEqual(response.status_code, 200)
        self.assertEqual(response.body, b"challenge-token")

    async def test_openai_apps_challenge_is_unavailable_without_token(self):
        with patch.dict(server.os.environ, {}, clear=False):
            server.os.environ.pop("OPENAI_APPS_CHALLENGE_TOKEN", None)
            response = await server.openai_apps_challenge(None)

        self.assertEqual(response.status_code, 404)

    def test_private_and_unsupported_urls_are_rejected(self):
        for url in (
            "http://127.0.0.1/feed.zip",
            "http://10.0.0.1/feed.zip",
            "http://172.16.0.1/feed.zip",
            "http://192.168.0.1/feed.zip",
            "http://169.254.169.254/latest/meta-data/",
            "http://[::1]/feed.zip",
            "http://[fd00::1]/feed.zip",
            "http://100.64.0.1/feed.zip",
            "http://0.0.0.0/feed.zip",
            "http://224.0.0.1/feed.zip",
            "http://192.0.0.1/feed.zip",
        ):
            with self.subTest(url=url), self.assertRaises(server.ToolError) as private:
                server._allowed_url(url)
            self.assertEqual(private.exception.error_type, "PRIVATE_NETWORK_URL")

        with self.assertRaises(server.ToolError) as scheme:
            server._allowed_url("ftp://example.com/feed.zip")
        self.assertEqual(scheme.exception.error_type, "UNSUPPORTED_SCHEME")

    def test_ipv6_forms_embedding_a_private_ipv4_are_rejected(self):
        # Must hold on every Python version: older 3.12 releases classify some of these ranges
        # as global, so the embedded IPv4 is checked explicitly.
        for host in ("[::ffff:127.0.0.1]", "[::ffff:a9fe:a9fe]", "[64:ff9b::7f00:1]",
                     "[64:ff9b::a9fe:a9fe]", "[2002:7f00:1::]", "[2002:a9fe:a9fe::]",
                     "[2001:0:4136:e378:8000:63bf:80ff:fffe]"):
            with self.subTest(host=host), self.assertRaises(server.ToolError) as error:
                server._allowed_url(f"http://{host}/feed.zip")
            self.assertEqual(error.exception.error_type, "PRIVATE_NETWORK_URL")

    def test_embedded_ipv4_extraction(self):
        import ipaddress
        self.assertEqual(server._embedded_ipv4(ipaddress.ip_address("64:ff9b::7f00:1")),
                         [ipaddress.ip_address("127.0.0.1")])
        self.assertEqual(server._embedded_ipv4(ipaddress.ip_address("8.8.8.8")), [])
        self.assertFalse(server._is_blocked_address(ipaddress.ip_address("8.8.8.8")))

    def test_public_hostname_is_checked_against_resolved_addresses(self):
        with patch(
            "server.socket.getaddrinfo",
            return_value=[(None, None, None, None, ("8.8.8.8", 443))],
        ):
            server._allowed_url("https://feeds.example.test/feed.zip")

    async def test_download_transport_uses_checked_ip_and_original_host(self):
        seen_hosts = []

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                seen_hosts.append(self.headers["Host"])
                self.send_response(200)
                self.end_headers()
                self.wfile.write(b"ok")

            def log_message(self, *_args):
                return None

        httpd = HTTPServer(("127.0.0.1", 0), Handler)
        thread = threading.Thread(target=httpd.serve_forever, daemon=True)
        thread.start()
        try:
            transport = server._PinnedIPTransport("127.0.0.1", "feeds.example.test")
            async with httpx.AsyncClient(transport=transport) as client:
                response = await client.get(
                    f"http://feeds.example.test:{httpd.server_port}/feed.zip"
                )
            self.assertEqual(response.status_code, 200)
            self.assertEqual(response.content, b"ok")
            self.assertEqual(seen_hosts, [f"feeds.example.test:{httpd.server_port}"])
        finally:
            httpd.shutdown()
            httpd.server_close()
            thread.join(timeout=2)

    async def test_analyzer_timeout_kills_subprocess(self):
        process = _SlowProcess()
        with patch.object(server, "ANALYZER_TIMEOUT_SECONDS", 0.001), patch(
            "server.asyncio.create_subprocess_exec", new_callable=AsyncMock, return_value=process
        ):
            with self.assertRaises(server.ToolError) as error:
                await server._validate_stream(_Response(), "en", None)

        self.assertEqual(error.exception.error_type, "ANALYZER_TIMEOUT")
        self.assertTrue(process.killed)
        self.assertGreaterEqual(process.wait_calls, 2)

    async def test_oversized_analyzer_output_is_rejected(self):
        process = _SlowProcess()
        process.stdout = _Pipe(b"x" * 1024, chunks=8)
        with patch.object(server, "MAX_OUTPUT_BYTES", 4 * 1024), patch(
            "server.asyncio.create_subprocess_exec", new_callable=AsyncMock, return_value=process
        ):
            with self.assertRaises(server.ToolError) as error:
                await server._validate_stream(_Response(), "en", None)
        self.assertEqual(error.exception.error_type, "OUTPUT_TOO_LARGE")

    async def test_output_within_limit_is_parsed(self):
        process = _SlowProcess()
        process.stdout = _Pipe(b'{"ok": true}')
        with patch(
            "server.asyncio.create_subprocess_exec", new_callable=AsyncMock, return_value=process
        ):
            result = await server._validate_stream(_Response(), "en", None)
        self.assertEqual(result.get("ok"), True)

    async def test_rules_timeout_kills_subprocess(self):
        class HangingRulesProcess(_SlowProcess):
            async def communicate(self):
                await asyncio.sleep(10)

        process = HangingRulesProcess()
        with patch.object(server, "ANALYZER_TIMEOUT_SECONDS", 0.001), patch(
            "server.asyncio.create_subprocess_exec", new_callable=AsyncMock, return_value=process
        ), patch.dict(server._rules_cache, {}, clear=True):
            result = await server.get_gtfs_rule("TRP_002")

        self.assertEqual(result["error"]["type"], "ANALYSIS_TIMEOUT")
        self.assertTrue(process.killed)
        self.assertGreaterEqual(process.wait_calls, 1)

    async def test_total_timeout_kills_process_and_deletes_url_config(self):
        process = _SlowProcess()
        created_paths = []
        real_named_temporary_file = tempfile.NamedTemporaryFile

        def capture_tempfile(*args, **kwargs):
            handle = real_named_temporary_file(*args, **kwargs)
            created_paths.append(handle.name)
            return handle

        with patch.object(server, "TOTAL_TIMEOUT_SECONDS", 0.001), patch(
            "server.asyncio.create_subprocess_exec", new_callable=AsyncMock, return_value=process
        ), patch.object(server.tempfile, "NamedTemporaryFile", side_effect=capture_tempfile):
            result = await server._run_bounded(
                lambda: server._validate_stream(
                    _Response(), "en", "https://feeds.example.test/gtfs.zip?token=secret"
                )
            )

        self.assertEqual(result["error"]["type"], "ANALYSIS_TIMEOUT")
        self.assertTrue(process.killed)
        self.assertGreaterEqual(process.wait_calls, 1)
        self.assertTrue(created_paths)
        self.assertTrue(all(not os.path.exists(path) for path in created_paths))

    async def test_download_limit_kills_subprocess(self):
        process = _SlowProcess()
        with patch.object(server, "MAX_DOWNLOAD_BYTES", 3), patch(
            "server.asyncio.create_subprocess_exec", new_callable=AsyncMock, return_value=process
        ):
            with self.assertRaises(server.ToolError) as error:
                await server._validate_stream(_LargeResponse(), "en", None)

        self.assertEqual(error.exception.error_type, "FILE_TOO_LARGE")
        self.assertEqual(error.exception.details["analyzer_web_url"], server.ANALYZER_WEB_URL)
        self.assertTrue(process.killed)

    async def test_analysis_slot_rejects_concurrent_work(self):
        await server._ANALYSIS_SLOTS.acquire()
        try:
            async def operation():
                return {"status": "ok"}

            result = await server._run_bounded(lambda: operation())
        finally:
            server._ANALYSIS_SLOTS.release()

        self.assertEqual(result["error"]["type"], "RESOURCE_LIMIT")

    def test_tool_error_is_json_safe(self):
        result = server._tool_error(server.ToolError("FILE_TOO_LARGE", "too big", limit=10))
        self.assertEqual(result, {"error": {"type": "FILE_TOO_LARGE", "message": "too big", "limit": 10}})

    async def test_subject_rate_limit_and_rule_id_normalization(self):
        class Meta:
            def model_dump(self, by_alias=False):
                return {"openai/subject": "subject-1"}

        class RequestContext:
            meta = Meta()

        class Context:
            request_context = RequestContext()

        with patch.object(server, "SUBJECT_RATE_LIMIT", 1), patch.object(
            server, "SUBJECT_RATE_WINDOW_SECONDS", 60
        ):
            server._SUBJECT_REQUESTS.clear()
            self.assertIsNone(await server._check_subject_rate_limit(Context()))
            error = await server._check_subject_rate_limit(Context())
        self.assertEqual(error.error_type, "RATE_LIMIT")

        # Security review #6: rotating `openai/subject` must not bypass the service limit.
        def rotating(subject):
            class M:
                def model_dump(self, by_alias=False):
                    return {"openai/subject": subject}

            class RC:
                meta = M()

            class C:
                request_context = RC()

            return C()

        with patch.object(server, "GLOBAL_RATE_LIMIT", 5), patch.object(
            server, "GLOBAL_RATE_WINDOW_SECONDS", 60
        ):
            server._SUBJECT_REQUESTS.clear()
            server._GLOBAL_REQUESTS.clear()
            results = [await server._check_subject_rate_limit(rotating(f"s{i}")) for i in range(8)]
        server._GLOBAL_REQUESTS.clear()
        self.assertEqual([r is None for r in results], [True] * 5 + [False] * 3)
        self.assertEqual(results[-1].error_type, "RATE_LIMIT")

        with patch.dict(server._rules_cache, {"en": [{"id": "TRP_002", "title": "route_id missing"}]}, clear=True):
            rule = await server.get_gtfs_rule(" trp_002 ")
            unknown = await server.get_gtfs_rule("NOPE_999")
        self.assertEqual(rule["id"], "TRP_002")
        self.assertEqual(unknown["error"]["type"], "UNKNOWN_RULE")


if __name__ == "__main__":
    unittest.main()
