from invoke import task

CHIP = "nRF52840_xxAA"
TARGET = "thumbv7em-none-eabihf"
DEFAULT_BIN = "main"

@task
def build(c, target=DEFAULT_BIN):
    print(f"--- Building {target} ---")
    c.run(f"cargo build --bin {target}", env={"CLICOLOR_FORCE": "1"})

@task
def run(c, target=DEFAULT_BIN):
    print(f"--- Running {target} ---")
    c.run(f"cargo run --bin {target}", env={"CLICOLOR_FORCE": "1"})

@task
def clean(c):
    print("--- Cleaning project ---")
    c.run("cargo clean")

@task
def attach(c, target=DEFAULT_BIN):
    log_format = '"[{t}] [{f:<13}] [{L}] {s}"'
    elf_path = f"target/{TARGET}/debug/{target}"
    print(f"--- Attaching to {target} (ELF: {elf_path}) ---")
    c.run(f"probe-rs attach --chip {CHIP} {elf_path} --log-format {log_format}", env={"CLICOLOR_FORCE": "1"})

@task
def size(c, target=DEFAULT_BIN):
    print(f"--- Checking size of {target} ---")
    c.run(f"cargo size --bin {target} -- -A -d")

