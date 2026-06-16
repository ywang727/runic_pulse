# RunicPulse

RunicPulse is an asynchronous, high-efficiency, bare-metal IoT firmware written in Rust, designed for the **Nordic nRF52840** microcontroller. It leverages the **Embassy** async runtime ecosystem to achieve low-power, robust execution of sensors, GPS, and LTE modem tasks.

## Key Features

* **Async-First Architecture**: Built on top of **Embassy** (`embassy-nrf`, `embassy-time`, `embassy-executor`), enabling efficient cooperative multitasking and interrupt-driven sleep states (`wfi`).
* **LTE & GPS Integration**: Interfaces with the Quectel BG95 modem via a custom asynchronous AT command client and dispatcher, allowing concurrent command queuing, event dispatching, and GPS/LTE status monitoring.
* **Sensor Drivers**: Uses asynchronous drivers for environmental sensing (BME280 for temp/humidity/pressure, VEML6030 for ambient light).
* **ADC Volt Monitoring**: Features a robust voltage-monitoring task supporting multiple operating modes (OneShot, Repeat with channel streaming, and Stop).
* **Timekeeping & Sync**: Manages synchronized system time (absolute Unix timestamp) using a local monotonic clock offset (`SYSTEM_TIME_OFFSET`). It automatically synchronizes from either GPS NMEA data or Cellular network `+CCLK` commands, maintaining highly accurate system time locally even when offline.
* **Cross-Platform Testability**: Pure string parsing and date conversion utilities (e.g. GPS NMEA parsing, Unix epoch calculators) are decoupled into a dedicated `utils` module, making them runnable and testable on both the host computer and the target single-board microcontroller.
* **Event-Driven & State Machine**: Implements a robust event-driven state machine (using the `statig` crate) for the core application FSM, rendering the system highly reactive, modular, and easily extensible.
* **Efficient Logging**: Real-time logging and string formatting over RTT using `defmt` to minimize runtime overhead and binary size.


---

## Prerequisites

Before building or running, ensure you have:
1. **Rust Toolchain**: `thumbv7em-none-eabihf` target installed.
   ```powershell
   rustup target add thumbv7em-none-eabihf
   ```
2. **Flash Tool**: `probe-rs` installed on your development host.
   ```powershell
   cargo install probe-rs --features cli
   ```
3. **Hardware**: An nRF52840-based development board  or your custom board connected via a debugger (J-Link / DAPLink). 
   
   * *Note: The firmware uses a split-resources design pattern. If you are using custom hardware with a different pinout, you can quickly adapt and remap the peripheral pins by simply modifying [src/resource.rs](file:///d:/dev/7/src/resource.rs).*

---

## Build and Run

### Build the Firmware
Compile the project for the default microcontroller target:
```powershell
cargo build
```

### Run on Hardware
Flash and run the main application binary on your connected nRF52840 board:
```powershell
cargo run
```
*Note: This command automatically flashes the board and streams real-time `defmt` logs via RTT using the `probe-rs` runner configured in `.cargo/config.toml`.*

### Alternative: Using Invoke Task Runner
If you have Python's `invoke` installed (`pip install invoke`), you can use it as a shortcut for common operations:
* **Build**: `inv build` (Compiles the default binary)
* **Run**: `inv run` (Flashes, runs, and displays logs)
* **Attach**: `inv attach` (Attaches to a running application to view logs without reflashing)
* **Size**: `inv size` (Prints memory usage/occupancy for Flash and RAM)
* **Clean**: `inv clean` (Cleans Cargo compilation artifacts)

---

## Testing Suite

RunicPulse features a comprehensive, multi-tiered testing strategy catering to different development workflows.

### 1. Host-Based Unit Tests
Fast unit tests of pure logic functions (like GPS time parsing) that run locally on your host machine without needing any hardware connected.

* **Command**:
  ```powershell
  cargo test-unit
  ```
  *(Alias for `cargo test --lib --target x86_64-pc-windows-msvc`)*

### 2. On-Device Integration/HIL Tests
Full-featured asynchronous Hardware-in-the-Loop (HIL) tests that run on the actual nRF52840 hardware. These tests initialize the Embassy runtime, spawn tasks, query sensors, control the BG95 modem, and verify real hardware peripherals.

These tests use a **Semihosting Auto-Exit** mechanism to automatically signal `probe-rs` to terminate upon completion, letting Cargo seamlessly advance to the next test target.

* **Command** (run all HIL tests sequentially):
  ```powershell
  cargo test-hil
  ```
  *(Alias for `cargo test --test test_volt --test test_sensors --test test_gps --test test_lte`)*

* **Command** (run a specific HIL test):
  ```powershell
  cargo test --test test_gps
  ```

### 3. On-Device Unit Tests (`defmt-test`)
Standard unit tests running directly on the hardware. Useful for verifying compiler target constraints (e.g. 32-bit alignments, integer widths) on the physical ARM CPU.

* **Command**:
  ```powershell
  cargo test --test test_defmt_example
  ```
