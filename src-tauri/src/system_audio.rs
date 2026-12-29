//! 本机系统声音采集：线上双轨在 macOS 上的候选人通道。
//! 用 Core Audio process tap（macOS 14.4+）录下其他应用播放的声音，转成 16kHz 单声道 PCM。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub const TARGET_RATE: f64 = 16000.0;

/// 界面上的提示：长时间全为静音时提醒检查权限，之后有声音则撤掉提醒
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    Silent,
    Active,
}

#[derive(Default)]
pub struct SystemAudio {
    running: Mutex<Option<Arc<AtomicBool>>>,
}

impl SystemAudio {
    /// 开始采集。首次使用时系统会弹出授权框，成功启动后才返回
    pub async fn start(
        &self,
        on_pcm: impl Fn(Vec<u8>) + Send + 'static,
        on_signal: impl Fn(Signal) + Send + 'static,
    ) -> Result<(), String> {
        self.stop();
        let stop = Arc::new(AtomicBool::new(false));
        if let Ok(mut running) = self.running.lock() {
            *running = Some(stop.clone());
        }
        let res = start_capture(stop, on_pcm, on_signal).await;
        if res.is_err() {
            self.stop();
        }
        res
    }

    pub fn stop(&self) {
        if let Ok(mut running) = self.running.lock() {
            if let Some(stop) = running.take() {
                stop.store(true, Ordering::Relaxed);
            }
        }
    }
}

#[cfg(target_os = "macos")]
use macos::start_capture;

#[cfg(not(target_os = "macos"))]
async fn start_capture(
    _stop: Arc<AtomicBool>,
    _on_pcm: impl Fn(Vec<u8>) + Send + 'static,
    _on_signal: impl Fn(Signal) + Send + 'static,
) -> Result<(), String> {
    Err("当前系统不支持直接采集系统声音，请改用共享窗口音频".to_string())
}

/// 按时间面积平均的流式重采样，兼顾降采样时的抗混叠，也支持低于 16kHz 的输入
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
struct Resampler {
    ratio: f64,
    need: f64,
    acc: f64,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl Resampler {
    fn new(input_rate: f64) -> Self {
        let ratio = input_rate / TARGET_RATE;
        Self { ratio, need: ratio, acc: 0.0 }
    }

    fn process(&mut self, input: &[f32]) -> Vec<i16> {
        let mut out = Vec::with_capacity((input.len() as f64 / self.ratio) as usize + 1);
        for &x in input {
            let mut left = 1.0;
            while left > 1e-9 {
                let take = self.need.min(left);
                self.acc += f64::from(x) * take;
                self.need -= take;
                left -= take;
                if self.need <= 1e-9 {
                    let v = (self.acc / self.ratio).clamp(-1.0, 1.0);
                    out.push((v * 32767.0).round() as i16);
                    self.acc = 0.0;
                    self.need = self.ratio;
                }
            }
        }
        out
    }
}

/// 没有应用播放声音时系统可能不回调。转写服务长时间收不到音频会断开，录音时间轴也会错位，
/// 所以落后实际时间超过 0.3 秒就补静音。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn silence_needed(elapsed_sec: f64, emitted: u64) -> usize {
    let expected = (elapsed_sec * TARGET_RATE) as u64;
    let lag = expected.saturating_sub(emitted);
    if lag > (TARGET_RATE * 0.3) as u64 {
        lag as usize
    } else {
        0
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use super::{silence_needed, Resampler, Signal};
    use objc2::rc::{autoreleasepool, Allocated, Retained};
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2::{msg_send, ClassType};
    use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString};
    use std::ffi::{c_char, c_void, CStr};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    type OSStatus = i32;
    type ObjectId = u32;
    type IOProcId = *mut c_void;
    type IOProc = unsafe extern "C" fn(
        ObjectId,
        *const c_void,
        *const AudioBufferList,
        *const c_void,
        *mut c_void,
        *const c_void,
        *mut c_void,
    ) -> OSStatus;
    type CreateTap = unsafe extern "C" fn(*const AnyObject, *mut ObjectId) -> OSStatus;
    type DestroyTap = unsafe extern "C" fn(ObjectId) -> OSStatus;

    const SYSTEM_OBJECT: ObjectId = 1;
    const SILENT_HINT_AFTER: Duration = Duration::from_secs(15);
    const UNSUPPORTED: &str =
        "直接采集系统声音需要 macOS 14.4 或更高版本。请升级系统，或点「设备」把候选人通道改为 BlackHole 等虚拟声卡";

    #[repr(C)]
    struct PropertyAddress {
        selector: u32,
        scope: u32,
        element: u32,
    }

    #[repr(C)]
    struct AudioBuffer {
        channels: u32,
        byte_size: u32,
        data: *const f32,
    }

    #[repr(C)]
    struct AudioBufferList {
        count: u32,
        buffers: [AudioBuffer; 1],
    }

    #[repr(C)]
    #[derive(Default)]
    struct StreamFormat {
        sample_rate: f64,
        format_id: u32,
        flags: u32,
        bytes_per_packet: u32,
        frames_per_packet: u32,
        bytes_per_frame: u32,
        channels: u32,
        bits: u32,
        reserved: u32,
    }

    #[link(name = "CoreAudio", kind = "framework")]
    extern "C" {
        fn AudioObjectGetPropertyData(
            id: ObjectId,
            addr: *const PropertyAddress,
            qualifier_size: u32,
            qualifier: *const c_void,
            size: *mut u32,
            data: *mut c_void,
        ) -> OSStatus;
        fn AudioHardwareCreateAggregateDevice(desc: *const c_void, id: *mut ObjectId) -> OSStatus;
        fn AudioHardwareDestroyAggregateDevice(id: ObjectId) -> OSStatus;
        fn AudioDeviceCreateIOProcID(
            id: ObjectId,
            proc_: IOProc,
            client: *mut c_void,
            out: *mut IOProcId,
        ) -> OSStatus;
        fn AudioDeviceDestroyIOProcID(id: ObjectId, proc_id: IOProcId) -> OSStatus;
        fn AudioDeviceStart(id: ObjectId, proc_id: IOProcId) -> OSStatus;
        fn AudioDeviceStop(id: ObjectId, proc_id: IOProcId) -> OSStatus;
    }

    extern "C" {
        fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
    }

    /// 旧系统没有 tap 函数，直接链接会让应用在旧系统上无法启动，所以运行时查找
    fn tap_functions() -> Option<(CreateTap, DestroyTap)> {
        const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;
        let find = |name: &CStr| {
            let p = unsafe { dlsym(RTLD_DEFAULT, name.as_ptr()) };
            (!p.is_null()).then_some(p)
        };
        let create = find(c"AudioHardwareCreateProcessTap")?;
        let destroy = find(c"AudioHardwareDestroyProcessTap")?;
        // SAFETY: 签名与 CoreAudio/AudioHardwareTapping.h 一致
        Some(unsafe {
            (
                std::mem::transmute::<*mut c_void, CreateTap>(create),
                std::mem::transmute::<*mut c_void, DestroyTap>(destroy),
            )
        })
    }

    fn get_property<T: Default>(id: ObjectId, selector: &[u8; 4]) -> Option<T> {
        let addr = PropertyAddress {
            selector: u32::from_be_bytes(*selector),
            scope: u32::from_be_bytes(*b"glob"),
            element: 0,
        };
        let mut value = T::default();
        let mut size = std::mem::size_of::<T>() as u32;
        let status = unsafe {
            AudioObjectGetPropertyData(
                id,
                &addr,
                0,
                std::ptr::null(),
                &mut size,
                (&mut value as *mut T).cast(),
            )
        };
        (status == 0).then_some(value)
    }

    fn default_output() -> Option<ObjectId> {
        get_property(SYSTEM_OBJECT, b"dOut")
    }

    fn tap_rate(tap: ObjectId) -> Option<f64> {
        get_property::<StreamFormat>(tap, b"tfmt")
            .map(|f| f.sample_rate)
            .filter(|r| *r >= 8000.0)
    }

    fn check(status: OSStatus, step: &str) -> Result<(), String> {
        if status == 0 {
            Ok(())
        } else {
            Err(format!("采集系统声音失败（{step}，错误码 {status}）"))
        }
    }

    /// 全局单声道 tap：收录所有应用的声音，不影响正常播放。返回描述对象和它的 UID
    fn tap_description() -> Result<(Retained<AnyObject>, Retained<NSString>), String> {
        let cls = AnyClass::get(c"CATapDescription").ok_or(UNSUPPORTED)?;
        let none: Retained<NSArray<NSNumber>> = NSArray::new();
        unsafe {
            let alloc: Allocated<AnyObject> = msg_send![cls, alloc];
            let desc: Option<Retained<AnyObject>> =
                msg_send![alloc, initMonoGlobalTapButExcludeProcesses: &*none];
            let desc = desc.ok_or(UNSUPPORTED)?;
            let _: () = msg_send![&*desc, setName: &*NSString::from_str("Interview Copilot")];
            let _: () = msg_send![&*desc, setPrivate: true];
            let uuid: Retained<AnyObject> = msg_send![&*desc, UUID];
            let uid: Retained<NSString> = msg_send![&*uuid, UUIDString];
            Ok((desc, uid))
        }
    }

    type Dict = NSDictionary<NSString, AnyObject>;

    fn dict(pairs: &[(&str, &AnyObject)]) -> Retained<Dict> {
        let keys: Vec<_> = pairs.iter().map(|(k, _)| NSString::from_str(k)).collect();
        let keys: Vec<&NSString> = keys.iter().map(|k| &**k).collect();
        let values: Vec<&AnyObject> = pairs.iter().map(|(_, v)| *v).collect();
        NSDictionary::from_slices(&keys, &values)
    }

    /// 只含 tap 的私有聚合设备。不挂输出设备，否则带麦耳机的麦克风会混进候选人通道
    fn aggregate_description(tap_uid: &NSString) -> Retained<Dict> {
        let yes = NSNumber::new_bool(true);
        let tap = dict(&[("uid", tap_uid.as_super().as_super()), ("drift", yes_obj(&yes))]);
        let taps = NSArray::from_slice(&[&*tap]);
        let name = NSString::from_str("Interview Copilot System Audio");
        let uid = NSString::from_str(&format!("interview-copilot.{}", uuid::Uuid::new_v4()));
        dict(&[
            ("name", name.as_super().as_super()),
            ("uid", uid.as_super().as_super()),
            ("private", yes_obj(&yes)),
            ("tapautostart", yes_obj(&yes)),
            ("taps", taps.as_super().as_super()),
        ])
    }

    fn yes_obj(n: &NSNumber) -> &AnyObject {
        n.as_super().as_super().as_super()
    }

    /// 音频线程只做混单声道和写缓冲，其余都放到采集线程
    unsafe extern "C" fn io_proc(
        _device: ObjectId,
        _now: *const c_void,
        input: *const AudioBufferList,
        _input_time: *const c_void,
        _output: *mut c_void,
        _output_time: *const c_void,
        client: *mut c_void,
    ) -> OSStatus {
        if input.is_null() || client.is_null() || (*input).count == 0 {
            return 0;
        }
        let buf = &(*input).buffers[0];
        if buf.data.is_null() || buf.channels == 0 {
            return 0;
        }
        let samples = std::slice::from_raw_parts(buf.data, buf.byte_size as usize / 4);
        let ch = buf.channels as usize;
        let shared = &*(client as *const Mutex<Vec<f32>>);
        if let Ok(mut queue) = shared.lock() {
            queue.extend(samples.chunks_exact(ch).map(|f| f.iter().sum::<f32>() / ch as f32));
        }
        0
    }

    /// 一次采集的全部系统资源，按创建的相反顺序释放
    struct Tap {
        destroy_tap: DestroyTap,
        tap: ObjectId,
        aggregate: ObjectId,
        proc_id: IOProcId,
        queue: Box<Mutex<Vec<f32>>>,
        rate: f64,
        output: Option<ObjectId>,
    }

    impl Tap {
        fn open() -> Result<Self, String> {
            autoreleasepool(|_| Self::open_inner())
        }

        fn open_inner() -> Result<Self, String> {
            let (create_tap, destroy_tap) = tap_functions().ok_or(UNSUPPORTED)?;
            let (desc, tap_uid) = tap_description()?;
            let mut t = Tap {
                destroy_tap,
                tap: 0,
                aggregate: 0,
                proc_id: std::ptr::null_mut(),
                queue: Box::new(Mutex::new(Vec::with_capacity(48000))),
                rate: 0.0,
                output: default_output(),
            };
            unsafe {
                check(create_tap(&*desc, &mut t.tap), "创建音频捕获")?;
                t.rate = tap_rate(t.tap).ok_or("采集系统声音失败（无法读取采样率）")?;
                let agg = aggregate_description(&tap_uid);
                check(
                    AudioHardwareCreateAggregateDevice(Retained::as_ptr(&agg).cast(), &mut t.aggregate),
                    "创建采集设备",
                )?;
                let client = (&*t.queue as *const Mutex<Vec<f32>>).cast_mut().cast();
                check(
                    AudioDeviceCreateIOProcID(t.aggregate, io_proc, client, &mut t.proc_id),
                    "注册回调",
                )?;
                check(AudioDeviceStart(t.aggregate, t.proc_id), "启动")?;
            }
            Ok(t)
        }

        fn drain(&self) -> Vec<f32> {
            self.queue.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default()
        }

        /// 面试中插拔耳机会换输出设备或采样率，需要重建
        fn outdated(&self) -> bool {
            default_output() != self.output || tap_rate(self.tap) != Some(self.rate)
        }
    }

    impl Drop for Tap {
        fn drop(&mut self) {
            unsafe {
                if !self.proc_id.is_null() {
                    AudioDeviceStop(self.aggregate, self.proc_id);
                    AudioDeviceDestroyIOProcID(self.aggregate, self.proc_id);
                }
                if self.aggregate != 0 {
                    AudioHardwareDestroyAggregateDevice(self.aggregate);
                }
                if self.tap != 0 {
                    (self.destroy_tap)(self.tap);
                }
            }
        }
    }

    pub async fn start_capture(
        stop: Arc<AtomicBool>,
        on_pcm: impl Fn(Vec<u8>) + Send + 'static,
        on_signal: impl Fn(Signal) + Send + 'static,
    ) -> Result<(), String> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        std::thread::Builder::new()
            .name("system-audio".to_string())
            .spawn(move || match Tap::open() {
                Ok(tap) => {
                    let _ = tx.send(Ok(()));
                    run(tap, &stop, on_pcm, on_signal);
                }
                Err(e) => {
                    let _ = tx.send(Err(e));
                }
            })
            .map_err(|e| format!("启动系统声音采集线程失败: {e}"))?;
        rx.await.map_err(|_| "系统声音采集线程异常退出".to_string())?
    }

    fn run(tap: Tap, stop: &AtomicBool, on_pcm: impl Fn(Vec<u8>), on_signal: impl Fn(Signal)) {
        let started = Instant::now();
        let mut last_check = started;
        let mut emitted: u64 = 0;
        let mut resampler = Resampler::new(tap.rate);
        let mut tap = Some(tap);
        let mut heard = false;
        let mut hinted = false;

        while !stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(100));

            if last_check.elapsed() >= Duration::from_secs(1) {
                last_check = Instant::now();
                if tap.as_ref().is_none_or(Tap::outdated) {
                    // 先释放旧的再建新的。设备切换瞬间可能失败，下一秒再试
                    tap = None;
                    match Tap::open() {
                        Ok(t) => {
                            resampler = Resampler::new(t.rate);
                            tap = Some(t);
                        }
                        Err(e) => eprintln!("{e}"),
                    }
                }
            }

            // 等待或重建期间可能已经停止，不能再把声音和提示带进下一场
            if stop.load(Ordering::Relaxed) {
                break;
            }
            let input = tap.as_ref().map(Tap::drain).unwrap_or_default();
            if !heard && input.iter().any(|s| *s != 0.0) {
                heard = true;
                on_signal(Signal::Active);
            }
            if !heard && !hinted && started.elapsed() >= SILENT_HINT_AFTER {
                hinted = true;
                on_signal(Signal::Silent);
            }

            let mut pcm = resampler.process(&input);
            // 中断后恢复的声音要接在静音之后，时间才对得上
            let gap = silence_needed(started.elapsed().as_secs_f64(), emitted + pcm.len() as u64);
            pcm.splice(0..0, std::iter::repeat_n(0, gap));
            if !pcm.is_empty() {
                emitted += pcm.len() as u64;
                on_pcm(pcm.iter().flat_map(|s| s.to_le_bytes()).collect());
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn builds_tap_and_aggregate_descriptions() {
            let (_, uid) = tap_description().expect("CATapDescription");
            assert_eq!(uid.to_string().len(), 36);
            assert_eq!(aggregate_description(&uid).count(), 5);
            assert!(tap_functions().is_some());
        }

        /// 需要声卡和系统授权，仅手动运行：cargo test live_capture -- --ignored --nocapture
        #[test]
        #[ignore]
        fn live_capture() {
            let tap = Tap::open().expect("open tap");
            std::thread::sleep(Duration::from_secs(3));
            let s = tap.drain();
            let peak = s.iter().fold(0f32, |m, x| m.max(x.abs()));
            println!("rate={} samples={} peak={peak}", tap.rate, s.len());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resamples_common_rates_across_chunks() {
        for rate in [8000usize, 16000, 24000, 44100, 48000, 96000] {
            let mut r = Resampler::new(rate as f64);
            let input = vec![0.5f32; rate];
            let out: Vec<i16> = input.chunks(441).flat_map(|c| r.process(c)).collect();
            assert!((out.len() as i64 - 16000).abs() <= 1, "{rate}: {}", out.len());
            assert!(out.iter().all(|v| (*v - 16384).abs() <= 1), "{rate}");
        }
    }

    #[test]
    fn clamps_loud_input() {
        assert_eq!(Resampler::new(16000.0).process(&[2.0, -2.0]), vec![32767, -32767]);
    }

    #[test]
    fn pads_only_when_lagging() {
        assert_eq!(silence_needed(1.0, 16000), 0);
        assert_eq!(silence_needed(1.0, 12000), 0);
        assert_eq!(silence_needed(1.0, 0), 16000);
        assert_eq!(silence_needed(1.0, 20000), 0);
    }
}
