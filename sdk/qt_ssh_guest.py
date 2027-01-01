"""Build a disposable, network-restricted QEMU SSH fixture from local files."""

import os
from pathlib import Path
import re
import shlex
import shutil
import subprocess
import tempfile


def guest_command(kernel: Path, root: Path, user: str, port: int) -> list[str]:
    """Prepare an initramfs under root and return a QEMU command.

    Only the host key, authorized public keys and configuration are copied
    from the SSH fixture. No host filesystem is mounted in the guest.
    """
    kernel, root = kernel.resolve(strict=True), root.resolve(strict=True)
    if not re.fullmatch(r"[a-z_][a-z0-9_-]*", user) or user in ("root", "sshd"):
        raise ValueError("Use a non-root fixture user")
    if not 1 <= port <= 65535:
        raise ValueError("Invalid SSH port")
    work = Path(tempfile.mkdtemp(prefix="ssh-guest-", dir=root))
    tree = work / "rootfs"
    tree.mkdir()

    def put(source, destination, mode=None):
        target = tree / destination.lstrip("/")
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, target)
        target.chmod(mode if mode is not None else (Path(source).stat().st_mode & 0o777))

    def write(destination, text, mode=0o644):
        target = tree / destination.lstrip("/")
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(text)
        target.chmod(mode)

    # Preserve the dynamic loader's expected absolute library paths.
    (tree / "usr/lib").mkdir(parents=True)
    (tree / "lib").symlink_to("usr/lib")
    binaries = ("/usr/sbin/sshd", "/usr/lib/openssh/sshd-session",
                "/usr/lib/openssh/sshd-auth")
    for binary in binaries:
        put(binary, binary, 0o755)
        listing = subprocess.check_output(["ldd", binary], text=True)
        if "not found" in listing:
            raise RuntimeError(f"Unresolved shared library for {binary}")
        for library in re.findall(r"(/[^\s()]+)", listing):
            put(library, library, 0o755)

    put("/usr/bin/busybox", "/bin/busybox", 0o755)
    for applet in ("sh", "mount", "mkdir", "chown", "ip", "cat", "ls",
                   "pwd", "id", "echo", "true", "sleep", "poweroff", "chmod",
                   "env", "cp", "rm", "uname", "printf"):
        (tree / "bin" / applet).symlink_to("busybox")
    write("/etc/passwd",
          f"root:x:0:0:root:/root:/bin/sh\n"
          f"sshd:x:74:74:sshd:/run/sshd:/bin/sh\n"
          f"{user}:x:1000:1000:Fixture:/home/{user}:/bin/sh\n")
    # Password authentication is disabled. An unlocked hash is needed for
    # OpenSSH's account check even when only public keys are accepted.
    password = subprocess.check_output(
        ["openssl", "passwd", "-6", "-salt", "qtguest", "fixture-disabled"],
        text=True,
    ).strip()
    write("/etc/shadow", f"root:!:19000:0:99999:7:::\n"
          f"sshd:!:19000:0:99999:7:::\n{user}:{password}:19000:0:99999:7:::\n", 0o600)
    write("/etc/group", f"root:x:0:\nsshd:x:74:\n{user}:x:1000:\n")
    write("/etc/nsswitch.conf", "passwd: files\ngroup: files\nshadow: files\nhosts: files dns\n")
    write("/etc/hosts", "127.0.0.1 localhost\n10.0.2.15 guest\n")
    put(root / "host", "/etc/ssh/host", 0o600)
    put(root / "authorized_keys", "/etc/ssh/authorized_keys", 0o644)
    original = (root / "sshd_config").read_text()
    if re.search(r"(?im)^\s*(ForceCommand|Include)\s", original):
        raise ValueError("Guest fixture does not support forced commands or includes")
    overrides = {"port", "listenaddress", "hostkey", "pidfile", "authorizedkeysfile"}
    lines = [line for line in original.splitlines()
             if not line.split() or line.split()[0].lower() not in overrides]
    write("/etc/ssh/sshd_config", "\n".join([
        "Port 22", "ListenAddress 10.0.2.15", "HostKey /etc/ssh/host",
        "PidFile /run/sshd.pid", "AuthorizedKeysFile /etc/ssh/authorized_keys",
        *lines, "",
    ]), 0o600)
    remote = tree / str(root / "remote").lstrip("/")
    (remote / "subfolder").mkdir(parents=True)
    (remote / "readme.md").write_bytes(b"Independent guest fixture\n")
    (tree / "home" / user).mkdir(parents=True, exist_ok=True)
    (tree / "run/sshd").mkdir(parents=True)
    remote_path = shlex.quote(str(root / "remote"))
    write("/init", f"""#!/bin/sh
export PATH=/usr/sbin:/usr/bin:/bin
mount -t devtmpfs devtmpfs /dev
exec </dev/console >/dev/console 2>&1
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mkdir -p /run/sshd /dev/pts
chmod 0755 /run/sshd
mount -t devpts devpts /dev/pts
ip link set lo up
ip link set eth0 up
ip addr add 10.0.2.15/24 dev eth0
ip route add default via 10.0.2.2
chown -R 1000:1000 /home/{user} {remote_path}
exec /usr/sbin/sshd -D -e -f /etc/ssh/sshd_config
""", 0o755)
    for directory in ("dev", "proc", "sys"):
        (tree / directory).mkdir(exist_ok=True)
    archive = work / "initramfs.cpio.gz"
    with archive.open("wb") as output:
        find = subprocess.Popen(["find", ".", "-print0"], cwd=tree, stdout=subprocess.PIPE)
        try:
            cpio = subprocess.Popen(["cpio", "--null", "-o", "-H", "newc", "--owner=0:0"],
                                    cwd=tree, stdin=find.stdout, stdout=subprocess.PIPE,
                                    stderr=subprocess.DEVNULL)
            find.stdout.close()
            try:
                subprocess.run(["gzip", "-n"], stdin=cpio.stdout, stdout=output, check=True)
            finally:
                cpio.stdout.close()
            if cpio.wait() or find.wait():
                raise RuntimeError("Could not build initramfs")
        finally:
            if find.poll() is None:
                find.kill()
    accel = "kvm:tcg" if os.access("/dev/kvm", os.R_OK | os.W_OK) else "tcg"
    return [
        "qemu-system-x86_64", "-machine", f"q35,accel={accel}", "-m", "1024",
        "-smp", "2", "-display", "none", "-monitor", "none", "-serial", "stdio",
        "-no-reboot", "-kernel", str(kernel), "-initrd", str(archive),
        "-append", "console=ttyS0 quiet panic=-1",
        "-netdev", f"user,id=net0,restrict=on,hostfwd=tcp:127.0.0.1:{port}-:22",
        "-device", "virtio-net-pci,netdev=net0",
    ]
