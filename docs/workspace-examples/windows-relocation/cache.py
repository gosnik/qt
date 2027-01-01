"""Exercise QT's native directory selector with real CMake caches on Linux."""

import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory


def run(*args):
    return subprocess.check_output(args, text=True).strip()


def probe(root):
    source = Path("crates/qt-llama-sys/build/backends.rs").resolve()
    (root / "main.rs").write_text(
        f'#![allow(dead_code)]\n#[path = r#"{source}"#] mod backends;\n'
        """
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).map(std::path::PathBuf::from).collect();
    let dir = backends::build_directory(
        &args[0], args[1].to_str().unwrap(), &args[2], &args[3], args[4].to_str(),
    );
    println!("{}", dir.display());
}
"""
    )
    selector = root / "select"
    run("rustc", "--edition=2024", root / "main.rs", "-o", selector)
    print(run("cmake", "--version").splitlines()[0])
    order = [
        ("first", "Ninja"),
        ("second", "Ninja"),
        ("first", "Ninja"),
        ("second", "Unix Makefiles"),
        ("second", "Ninja"),
    ]
    for job in ["build", "build-cpu"]:
        history = {}
        for checkout, generator in order:
            wrapper = root / checkout / "wrapper"
            wrapper.mkdir(exist_ok=True, parents=True)
            native = root / checkout / "native"
            native.mkdir(exist_ok=True)
            (wrapper / "CMakeLists.txt").write_text(
                "cmake_minimum_required(VERSION 3.14)\n"
                "project(relocation NONE)\n"
                'file(WRITE "${CMAKE_BINARY_DIR}/resolved" "${CMAKE_SOURCE_DIR}|${QT_LLAMA_CPP_DIR}")\n'
            )
            path = Path(run(selector, root / "shared target", job, wrapper, native, generator))
            key = checkout, generator
            if key in history:
                assert history[key] == path
            else:
                assert path not in history.values()
            history[key] = path
            run("cmake", "-S", wrapper, "-B", path, "-G", generator, f"-DQT_LLAMA_CPP_DIR={native}")
            run("cmake", "--build", path)
            for (name, gen), directory in history.items():
                expected = f"{root / name / 'wrapper'}|{root / name / 'native'}"
                assert (directory / "resolved").read_text() == expected
                cache = (directory / "CMakeCache.txt").read_text()
                assert f"CMAKE_GENERATOR:INTERNAL={gen}\n" in cache
            print(job, checkout, generator, "PASS")


if __name__ == "__main__":
    with TemporaryDirectory(prefix="qt cmake ") as temp:
        probe(Path(temp))
