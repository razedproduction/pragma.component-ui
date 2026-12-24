//! What the GPU examples and the GPU test share: the adapter by name through **native Vulkan**
//! (DECISIONS.md #71), a run under the Khronos validation layer, and the time each part of a
//! frame takes.

use std::error::Error;
use std::io::{BufRead as _, BufReader, Write as _};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use pragma_renderer::pragma_rhi::{
    Adapter, Backend, Backends, DeviceType, Instance, InstanceDescriptor, Provider,
};

type Res<T> = Result<T, Box<dyn Error>>;

/// The instance and its adapter called `name`: `null` (no GPU), `any` (a discrete GPU if there is
/// one), `lavapipe` (Mesa's software driver), or a part of the adapter's name.
pub fn open(name: &str) -> Res<(Instance, Adapter)> {
    if name == "null" {
        let instance = Instance::new(&InstanceDescriptor::null());
        let adapter = instance.adapters().pop().ok_or("no null adapter")?;
        return Ok((instance, adapter));
    }
    let vulkan = InstanceDescriptor {
        backends: Backends::VULKAN,
        ..InstanceDescriptor::default()
    };
    let unavailable =
        |e| format!("no Vulkan 1.2 device found ({e}); is a Vulkan driver installed?");
    let instance = Instance::try_new(&vulkan, Provider::Native).map_err(unavailable)?;
    let mut adapters = instance.try_adapters().map_err(unavailable)?;
    adapters.retain(|a| a.info().backend == Backend::Vulkan);
    adapters.sort_by_key(|a| a.info().device_type != DeviceType::DiscreteGpu);
    let names: Vec<String> = adapters.iter().map(|a| a.info().name.clone()).collect();
    let wanted = name.to_lowercase();
    let found = adapters.into_iter().find(|a| {
        let info = a.info();
        match name {
            "any" => true,
            "lavapipe" => info.device_type == DeviceType::Cpu && info.name.contains("llvmpipe"),
            _ => info.name.to_lowercase().contains(&wanted),
        }
    });
    let adapter = found.ok_or_else(|| match names.as_slice() {
        [] => "no Vulkan 1.2 device found; is a Vulkan driver installed?".to_owned(),
        names => format!("no Vulkan device `{name}`; there are: {}", names.join(", ")),
    })?;
    Ok((instance, adapter))
}

/// `WIDTHxHEIGHT`.
pub fn parse_size(text: &str) -> Res<(u32, u32)> {
    let (w, h) = text.split_once('x').ok_or("a size is WIDTHxHEIGHT")?;
    let size = (w.parse()?, h.parse()?);
    if size.0 == 0 || size.1 == 0 {
        return Err("a size is not zero".into());
    }
    Ok(size)
}

// -------------------------------------------------------------------------------------------
// Validation.

/// The layer's settings: synchronization checks, everything to standard output.
const SETTINGS: &str = "khronos_validation.validate_sync = true
khronos_validation.report_flags = warn,error,info
khronos_validation.debug_action = VK_DBG_LAYER_ACTION_LOG_MSG
khronos_validation.log_filename = stdout
";

/// Runs this program again with `args` under the Khronos validation layer with its
/// synchronization checks. Fails on any message of the layer, and when nothing shows that the
/// checks were on (the layer is not installed). A new process, because the Vulkan loader reads
/// its environment once.
pub fn validated(args: &[String]) -> Res<ExitCode> {
    let settings =
        std::env::temp_dir().join(format!("pragma-ui-validation-{}", std::process::id()));
    std::fs::create_dir_all(&settings)?;
    let result = validated_with(args, &settings);
    std::fs::remove_dir_all(&settings)?;
    result
}

fn validated_with(args: &[String], settings: &std::path::Path) -> Res<ExitCode> {
    std::fs::write(settings.join("vk_layer_settings.txt"), SETTINGS)?;
    let mut child = Command::new(std::env::current_exe()?)
        .args(args)
        .env("VK_INSTANCE_LAYERS", "VK_LAYER_KHRONOS_validation")
        .env("VK_LAYER_SETTINGS_PATH", settings)
        .stdout(Stdio::piped())
        .spawn()?;
    let output = child.stdout.take().ok_or("no output")?;
    let (mut messages, mut synchronization) = (0u32, false);
    let mut out = std::io::stdout().lock();
    for line in BufReader::new(output).split(b'\n') {
        let line = line?;
        let text = String::from_utf8_lossy(&line);
        // Older layers print the checks as one list of flags, newer ones by name.
        synchronization |= text.contains("ENABLE_SYNCHRONIZATION_VALIDATION")
            || text.trim() == "- Synchronization";
        let low = text.to_lowercase();
        let message = [
            "validation error",
            "validation warning",
            "sync-hazard",
            "vuid-",
        ];
        messages += u32::from(message.iter().any(|m| low.contains(m)));
        writeln!(out, "{}", text.trim_end())?;
    }
    let status = child.wait()?;
    if !status.success() {
        return Err(format!("the validated run failed: {status}").into());
    }
    if messages > 0 {
        return Err(format!("{messages} lines of the validation layer").into());
    }
    if !synchronization {
        return Err(
            "no sign of synchronization validation: is the Khronos layer installed?".into(),
        );
    }
    writeln!(out, "validation: no message, synchronization checks on")?;
    Ok(ExitCode::SUCCESS)
}

// -------------------------------------------------------------------------------------------
// Times.

/// A part of a frame.
#[derive(Clone, Copy)]
pub enum Part {
    Ui,
    Bridge,
    Render,
    Readback,
    Rasterizer,
    Images,
}

/// The CPU time of each part, per frame.
#[derive(Default)]
pub struct Times {
    parts: [Vec<Duration>; 6],
}

impl Times {
    /// Runs `work` and books its time on `part`.
    pub fn time<T>(&mut self, part: Part, work: impl FnOnce() -> T) -> T {
        let start = Instant::now();
        let result = work();
        if let Some(times) = self.parts.get_mut(part as usize) {
            times.push(start.elapsed());
        }
        result
    }

    /// Median and longest of each part, in microseconds, and its sum.
    pub fn print(&mut self) {
        let names = [
            "ui",
            "bridge",
            "render",
            "read back",
            "software rasterizer",
            "images",
        ];
        for (name, times) in names.iter().zip(&mut self.parts) {
            times.sort_unstable();
            let Some((median, longest)) = times.get(times.len() / 2).zip(times.last()) else {
                continue;
            };
            println!(
                "time: {name:19} median {:9.1} us, longest {:9.1} us, total {:7.2} s",
                median.as_secs_f64() * 1e6,
                longest.as_secs_f64() * 1e6,
                times.iter().sum::<Duration>().as_secs_f64()
            );
        }
    }
}
