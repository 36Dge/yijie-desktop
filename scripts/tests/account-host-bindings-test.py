import json
import runpy
import socket
import sys
import unittest
import uuid
from pathlib import Path
from unittest.mock import Mock

scripts = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(scripts))
serve_host_bindings = runpy.run_path(str(scripts / "login-local.py"))["serve_host_bindings"]


class AccountHostBindingsTest(unittest.TestCase):
    def test_two_verified_workspaces_use_one_client_connection(self):
        owners = [(uuid.uuid4(), uuid.uuid4()) for _ in range(2)]
        identities = [str(uuid.uuid4()) for _ in owners]
        issue = Mock(side_effect=identities)
        operator, client = socket.socketpair()
        with operator, client, operator.makefile("rwb", buffering=0) as channel:
            for user, tenant in owners:
                request = json.dumps({"user_id": str(user), "tenant_id": str(tenant)})
                client.sendall((request + "\n").encode())
            client.shutdown(socket.SHUT_WR)
            serve_host_bindings(channel, issue)
            operator.shutdown(socket.SHUT_WR)
            with client.makefile("rb") as replies:
                self.assertEqual(replies.read().decode().splitlines(), identities)
        self.assertEqual([call.args for call in issue.call_args_list], owners)


if __name__ == "__main__":
    unittest.main()
