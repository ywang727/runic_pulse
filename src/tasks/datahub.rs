use embassy_sync::blocking_mutex::raw::ThreadModeRawMutex;
use embassy_sync::mutex::Mutex;
use embassy_sync::signal::Signal;
use embassy_time::{Duration, Timer};
use heapless::spsc::Queue;

use crate::tasks::gps::GpsData;
use crate::tasks::lte_manager::lte_init::ModemInfo;
use crate::tasks::sensors::SensorsData;

// ---------------------------------------------------------------------------
// Telemetry Data Structure and Datahub State
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, defmt::Format, Default)]
pub struct TelemetryPayload {
    pub timestamp: u64,
    pub volt: f32,
    pub temp: f32,
    pub humidity: f32,
    pub pressure: f32,
    pub lux: u16,
    pub gps_lat: f32,
    pub gps_lon: f32,
    pub gps_alt: f32,
    pub gps_speed: f32,
    pub imei: heapless::String<20>,
}

use core::mem::MaybeUninit;

// Magic number to detect if RAM contains valid data (warm boot) or garbage (cold boot)
const DATAHUB_MAGIC: u32 = 0xDECAFBAD;

#[repr(C)]
struct UninitRingBuffer {
    magic: u32,
    queue: Queue<TelemetryPayload, 16>,
}

#[unsafe(link_section = ".uninit")]
static mut UNINIT_BUFFER: MaybeUninit<UninitRingBuffer> = MaybeUninit::uninit();

struct DatahubState {
    current_volt: f32,
    current_sensors: SensorsData,
    current_gps: GpsData,
    current_lte: Option<ModemInfo>,
    wakeup_uptime: u64,
}

static DATAHUB: Mutex<ThreadModeRawMutex, DatahubState> = Mutex::new(DatahubState {
    current_volt: 0.0,
    current_sensors: SensorsData {
        temp: None,
        humidity: None,
        pressure: None,
        lux: None,
    },
    current_gps: GpsData {
        lat: 0.0,
        lon: 0.0,
        alt: 0.0,
        speed: 0.0,
    },
    current_lte: None,
    wakeup_uptime: 0,
});

pub unsafe fn init_datahub() {
    unsafe {
        let ptr = (*core::ptr::addr_of_mut!(UNINIT_BUFFER)).as_mut_ptr();
        let magic_ptr = core::ptr::addr_of!((*ptr).magic);
        let magic_val = core::ptr::read(magic_ptr);

        if magic_val != DATAHUB_MAGIC {
            defmt::info!("Datahub: Cold boot detected. Re-initializing RingBuffer.");
            core::ptr::write(
                ptr,
                UninitRingBuffer {
                    magic: DATAHUB_MAGIC,
                    queue: Queue::new(),
                },
            );
        } else {
            let storage = &*ptr;
            defmt::info!(
                "Datahub: Warm boot detected! Preserved {} payloads in RingBuffer.",
                storage.queue.len()
            );
        }
    }
}

pub async fn store_clear() {
    let mut state = DATAHUB.lock().await;
    state.current_volt = 0.0;
    state.current_sensors = SensorsData {
        temp: None,
        humidity: None,
        pressure: None,
        lux: None,
    };
    state.current_gps = GpsData::default();
    state.current_lte = None;
    state.wakeup_uptime = embassy_time::Instant::now().as_secs();
    crate::tasks::time_sync::clear_time_sync_flag();
    defmt::info!(
        "Datahub: cleared active cycle cache, recorded wakeup uptime, and cleared time sync flag"
    );
}

pub async fn store_volt(volt: f32) {
    let mut state = DATAHUB.lock().await;
    state.current_volt = volt;
    defmt::info!("Datahub: stored voltage = {}V", volt);
}

pub async fn store_sensors(data: SensorsData) {
    let mut state = DATAHUB.lock().await;
    state.current_sensors = data;
    defmt::info!("Datahub: stored sensors = {:?}", data);
}

pub async fn store_gps(data: GpsData) {
    let mut state = DATAHUB.lock().await;
    state.current_gps = data;
    defmt::info!("Datahub: stored GPS data = {:?}", data);
}

pub async fn store_lte(info: ModemInfo) {
    let mut state = DATAHUB.lock().await;
    state.current_lte = Some(info);
    defmt::info!("Datahub: stored LTE/Modem info");
}

pub async fn commit_payload() {
    let state = DATAHUB.lock().await;
    let now = embassy_time::Instant::now().as_secs();
    let elapsed = now.saturating_sub(state.wakeup_uptime);
    let wakeup_timestamp = crate::tasks::time_sync::get_system_time().saturating_sub(elapsed);

    let payload = TelemetryPayload {
        timestamp: wakeup_timestamp,
        volt: state.current_volt,
        temp: state.current_sensors.temp.unwrap_or(0.0),
        humidity: state.current_sensors.humidity.unwrap_or(0.0),
        pressure: state.current_sensors.pressure.unwrap_or(0.0),
        lux: state.current_sensors.lux.unwrap_or(0),
        gps_lat: state.current_gps.lat,
        gps_lon: state.current_gps.lon,
        gps_alt: state.current_gps.alt,
        gps_speed: state.current_gps.speed,
        imei: state
            .current_lte
            .as_ref()
            .map(|info| info.imei.clone())
            .unwrap_or_default(),
    };

    defmt::info!("committing payload: {:?}", payload);

    unsafe {
        let storage = (*core::ptr::addr_of_mut!(UNINIT_BUFFER)).assume_init_mut();
        if storage.queue.enqueue(payload.clone()).is_err() {
            defmt::warn!("ring buffer is FULL! Evicting oldest payload.");
            let _ = storage.queue.dequeue();
            let _ = storage.queue.enqueue(payload);
        }
    }
    DATA_READY_SIGNAL.signal(());
}

pub async fn dequeue_payload() -> Option<TelemetryPayload> {
    let _state = DATAHUB.lock().await;
    unsafe {
        let storage = (*core::ptr::addr_of_mut!(UNINIT_BUFFER)).assume_init_mut();
        storage.queue.dequeue()
    }
}

pub async fn peek_payload() -> Option<TelemetryPayload> {
    let _state = DATAHUB.lock().await;
    unsafe {
        let storage = (*core::ptr::addr_of_mut!(UNINIT_BUFFER)).assume_init_mut();
        storage.queue.peek().cloned()
    }
}

pub async fn read_payload() -> Option<TelemetryPayload> {
    dequeue_payload().await
}

// ---------------------------------------------------------------------------
// Telemetry Transmission Signals and Task
// ---------------------------------------------------------------------------

static DATA_READY_SIGNAL: Signal<ThreadModeRawMutex, ()> = Signal::new();
static ACK_SIGNAL: Signal<ThreadModeRawMutex, DataackAck> = Signal::new();

#[derive(Clone, Copy, Debug, defmt::Format)]
pub enum DataackAck {
    Success,
    Timeout,
}

#[embassy_executor::task]
pub async fn datasend_task(at: crate::tasks::at::AtParserHandle) {
    defmt::info!("Datasend task started");
    loop {
        // Wait until new data is committed to the queue
        DATA_READY_SIGNAL.wait().await;
        defmt::info!("datasend_task: Data ready signal received, processing queue...");

        while let Some(payload) = peek_payload().await {
            loop {
                defmt::info!("datasend_task: Sending payload = {:?}", payload);

                // Reset the ACK signal status before waiting
                ACK_SIGNAL.reset();

                // Concurrently run the ACK timeout wait and the actual network sender
                let send_action = async {
                    // Create protocol dynamically based on get_protocol()
                    let client = match crate::tasks::lte_manager::comm::get_protocol() {
                        1 => crate::tasks::lte_manager::comm::Protocol::Mqtt(
                            crate::tasks::lte_manager::comm::mqtt::Mqtt::new(at.clone()),
                        ),
                        _ => crate::tasks::lte_manager::comm::Protocol::Coap(
                            crate::tasks::lte_manager::comm::coap::Coap::new(at.clone()),
                        ),
                    };

                    // 1. 初始化协议配置
                    if let Err(e) = client.init().await {
                        defmt::error!("datasend_task: client init failed: {:?}", e);
                        ACK_SIGNAL.signal(DataackAck::Timeout);
                        return;
                    }

                    // 2. 连接服务器
                    if let Err(e) = client.connect().await {
                        defmt::error!("datasend_task: client connect failed: {:?}", e);
                        ACK_SIGNAL.signal(DataackAck::Timeout);
                        return;
                    }

                    // 3. 将 TelemetryPayload 序列化为 JSON 字符串
                    use core::fmt::Write;
                    let mut payload_str = heapless::String::<256>::new();
                    let _ = write!(
                        payload_str,
                        "{{\"ts\":{},\"v\":{},\"t\":{},\"h\":{},\"p\":{},\"l\":{},\"lat\":{},\"lon\":{},\"alt\":{},\"spd\":{},\"imei\":\"{}\"}}",
                        payload.timestamp,
                        payload.volt,
                        payload.temp,
                        payload.humidity,
                        payload.pressure,
                        payload.lux,
                        payload.gps_lat,
                        payload.gps_lon,
                        payload.gps_alt,
                        payload.gps_speed,
                        payload.imei.as_str()
                    );

                    // 4. 发送数据
                    let send_res = client.send(payload_str.as_bytes()).await;

                    // Delay 2 seconds to allow the cellular module to flush its TX buffers
                    Timer::after(Duration::from_secs(2)).await;

                    // Clean up and disconnect
                    let _ = client.disconnect().await;

                    match send_res {
                        Ok(_) => {
                            ACK_SIGNAL.signal(DataackAck::Success);
                        }
                        Err(e) => {
                            defmt::error!("datasend_task: send failed: {:?}", e);
                            Timer::after(Duration::from_millis(1000)).await;
                            ACK_SIGNAL.signal(DataackAck::Timeout);
                        }
                    }
                };

                let wait_ack =
                    embassy_time::with_timeout(Duration::from_secs(10), ACK_SIGNAL.wait());

                let (ack_res, _) = embassy_futures::join::join(wait_ack, send_action).await;

                match ack_res {
                    Ok(DataackAck::Success) => {
                        defmt::info!("datasend_task: Received ACK from server: Success");
                        break;
                    }
                    _ => {
                        defmt::warn!("datasend_task: Send failed or timed out! Retrying send...");
                        Timer::after(Duration::from_millis(2000)).await;
                    }
                }
            }

            // Consume (dequeue) the payload once ACK is successfully received
            let _ = dequeue_payload().await;
        }

        // Send a signal to the AppFSM indicating that all data has been successfully sent
        defmt::info!("datasend_task: Queue is empty, signaling AppFSM that data is sent.");
        crate::tasks::app::APP_SIGNAL.signal(crate::tasks::app::AppEvent::Evt_Ext_DataSent);
    }
}
