"""Own Vite for one local account launch, including its normal logout/reopen loop."""
from contextlib import ExitStack, contextmanager
import os
from pathlib import Path
import select
import subprocess
import uuid


@contextmanager
def account_dev_ui(root, account_env):
    run = str(uuid.uuid4())
    # Both children run in this checkout. A relative Unix socket address works
    # even when the absolute project path exceeds Darwin's sun_path limit.
    address = Path(".local/feat179") / f"ui-{run}" / "vite.sock"
    folder = (root / address).parent
    with ExitStack() as cleanup:
        folder.mkdir(mode=0o700)
        cleanup.callback(folder.rmdir)
        cleanup.callback((root / address).unlink, missing_ok=True)
        env = {k: v for k, v in account_env.items()
               if k in {"PATH", "HOME", "TMPDIR", "LANG"} or k.startswith(("LC_", "VITE_YIJIE_"))}
        read_fd, write_fd = os.pipe()
        ready = cleanup.enter_context(os.fdopen(read_fd, "rb", buffering=0))
        try:
            vite = subprocess.Popen(
                ["node", str(root / "scripts/account-dev-ui.mjs"), str(address), str(write_fd)],
                cwd=root, env=env, stdin=subprocess.PIPE, pass_fds=(write_fd,),
            )
        finally:
            os.close(write_fd)
        # LIFO: release stdin first, then wait for normal Vite/WebSocket shutdown.
        cleanup.callback(vite.wait)
        cleanup.callback(vite.stdin.close)
        if not select.select([ready], [], [], 60)[0] or ready.read(1) != b"1":
            raise ValueError("账号前端未就绪，请检查启动日志及本机 1421 端口。")
        yield {"YIJIE_ACCOUNT_UI_RUN": run}
        if vite.poll() is not None:
            raise ValueError("本次账号前端服务已提前退出，请检查启动日志。")
