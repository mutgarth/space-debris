"""Exercise the extracted scanner with a real build and local Ollama, report only."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time


def require(ok, reason):
    if not ok:
        raise RuntimeError(reason)


def verify(cli, home):
    project = home / "Developer" / "sample"
    (project / "src").mkdir(parents=True)
    (project / "Cargo.toml").write_text(
        '[package]\nname="sample"\nversion="0.1.0"\nedition="2021"\n[workspace]\n'
    )
    (project / "src/main.rs").write_text('fn main() { println!("sample"); }\n')
    # Keep a real Cargo build inside its build script while probing the profile.
    (project / "build.rs").write_text("""
fn main() {
    println!("cargo:rerun-if-env-changed=FIXTURE_PAUSE");
    if std::env::var_os("FIXTURE_PAUSE").is_some() {
        std::fs::write("ready", b"").unwrap();
        for _ in 0..600 {
            if std::path::Path::new("release").exists() { return; }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        panic!("fixture timed out");
    }
}
""")
    env = {k: v for k, v in os.environ.items() if k not in (
        "RUSTFLAGS", "RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER", "CARGO_ENCODED_RUSTFLAGS",
        "FIXTURE_PAUSE")}
    env["CARGO_INCREMENTAL"] = "1"
    cargo = ["cargo", "check", "--offline", "--target-dir", str(project / "target")]
    subprocess.run(cargo, env=env, cwd=project, check=True)
    cache = project / "target/debug/incremental"
    session = next(p.parent for p in cache.glob("sample-*/s-*/dep-graph.bin"))
    padding = session / "fixture-padding.o"
    with padding.open("xb") as stream:
        for _ in range(101):
            stream.write(b"F" * 1048576)

    def scan():
        subprocess.run([cli, "scan", "report"], env=dict(env, HOME=str(home)),
                       stdout=subprocess.DEVNULL, check=True, timeout=60)
        report = json.loads((home / "Library/Application Support/space-scout/latest.json").read_text())
        require(report["mode"] == "report" and padding.exists(), "unexpected action")
        item = next(i for i in report["items"] if i["path"] == str(cache))
        print(item["decision"], item["reason"], flush=True)
        return item

    with subprocess.Popen(cargo, env=dict(env, FIXTURE_PAUSE="yes"), cwd=project) as child:
        try:
            for _ in range(300):
                if (project / "ready").exists() or child.poll() is not None:
                    break
                time.sleep(.1)
            require((project / "ready").exists() and child.poll() is None, "build did not pause")
            busy = scan()
            require(busy["decision"] == "reject" and "build lock unavailable" in busy["reason"],
                    "active Cargo build was not protected")
        finally:
            (project / "release").touch()
        require(child.wait(timeout=30) == 0, "Cargo failed")
    config = home / ".config/space-scout/config.toml"
    config.parent.mkdir(parents=True)
    config.write_text('[model]\nname="space-debris-fixture-missing:never-installed"\n')
    missing = scan()
    require(missing["decision"] == "reject" and missing["reason"] == "model unavailable or invalid",
            "missing model did not block approval")
    config.unlink()
    idle = scan()
    require(idle["decision"] == "approve" and idle["action"] == "reported", "idle fixture missed")
    protected = cache / "keep.txt"
    protected.write_text("private fixture")
    require(scan()["decision"] == "reject" and protected.read_text() == "private fixture",
            "unexpected file was not protected")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        verify(Path(sys.argv[1]).resolve(strict=True), Path(tmp).resolve())
