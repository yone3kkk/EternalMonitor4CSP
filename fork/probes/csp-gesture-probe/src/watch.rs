//! Measures how CSP's view moves during a gesture, so a one-frame jump shows
//! up as a number instead of relying on the eye. A background thread takes
//! every frame Windows composes (DXGI desktop duplication; a GDI grab missed
//! most of them) and tracks the red paper of the test canvas: its area
//! (zoom), centroid (pan) and principal-axis angle (rotate).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Instant;

use windows::core::Interface;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_BOX,
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE,
    D3D11_MAP_READ, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput1, IDXGIOutputDuplication, IDXGIResource,
    DXGI_OUTDUPL_FRAME_INFO,
};

#[derive(Clone, Copy, Debug)]
pub struct Sample {
    /// When the frame was taken; `t_ms` is filled from it in `finish`.
    pub at: Instant,
    /// Milliseconds from the gesture's start; negative for the baseline.
    pub t_ms: f64,
    pub area: f64,
    pub cx: f64,
    pub cy: f64,
    pub angle_deg: f64,
}

pub struct Watcher {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<Vec<Sample>>,
}

impl Watcher {
    /// Returns once duplication is running, so no early frame is lost.
    pub fn start(rect: RECT) -> Watcher {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            let duplicator = Duplicator::new(rect).expect("desktop duplication");
            let _ = ready_tx.send(());
            duplicator.run(&flag)
        });
        let _ = ready_rx.recv();
        Watcher { stop, thread }
    }

    /// Stops and times every frame from `gesture_start`, which is only known
    /// after duplication has started.
    pub fn finish(self, gesture_start: Instant) -> Vec<Sample> {
        self.stop.store(true, Ordering::Relaxed);
        let mut samples = self.thread.join().expect("watcher thread");
        for s in &mut samples {
            s.t_ms = signed_ms(s.at, gesture_start);
        }
        samples
    }
}

struct Duplicator {
    context: ID3D11DeviceContext,
    duplication: IDXGIOutputDuplication,
    staging: ID3D11Texture2D,
    /// `rect` in the output's own coordinates.
    area: D3D11_BOX,
    rect: RECT,
}

impl Duplicator {
    /// Duplicates the output that holds `rect`'s top-left corner.
    fn new(rect: RECT) -> windows::core::Result<Duplicator> {
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            let mut adapter_index = 0;
            while let Ok(adapter) = factory.EnumAdapters1(adapter_index) {
                adapter_index += 1;
                let mut output_index = 0;
                while let Ok(output) = adapter.EnumOutputs(output_index) {
                    output_index += 1;
                    let desk = output.GetDesc()?.DesktopCoordinates;
                    let inside = rect.left >= desk.left
                        && rect.left < desk.right
                        && rect.top >= desk.top
                        && rect.top < desk.bottom;
                    if !inside {
                        continue;
                    }
                    let mut device: Option<ID3D11Device> = None;
                    let mut context: Option<ID3D11DeviceContext> = None;
                    D3D11CreateDevice(
                        &adapter,
                        D3D_DRIVER_TYPE_UNKNOWN,
                        None,
                        D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                        None,
                        D3D11_SDK_VERSION,
                        Some(&mut device),
                        None,
                        Some(&mut context),
                    )?;
                    let device = device.expect("device");
                    let duplication = output.cast::<IDXGIOutput1>()?.DuplicateOutput(&device)?;
                    let (width, height) = (
                        (rect.right - rect.left) as u32,
                        (rect.bottom - rect.top) as u32,
                    );
                    let desc = D3D11_TEXTURE2D_DESC {
                        Width: width,
                        Height: height,
                        MipLevels: 1,
                        ArraySize: 1,
                        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        SampleDesc: DXGI_SAMPLE_DESC {
                            Count: 1,
                            Quality: 0,
                        },
                        Usage: D3D11_USAGE_STAGING,
                        BindFlags: 0,
                        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                        MiscFlags: 0,
                    };
                    let mut staging = None;
                    device.CreateTexture2D(&desc, None, Some(&mut staging))?;
                    let left = (rect.left - desk.left) as u32;
                    let top = (rect.top - desk.top) as u32;
                    return Ok(Duplicator {
                        context: context.expect("context"),
                        duplication,
                        staging: staging.expect("staging"),
                        area: D3D11_BOX {
                            left,
                            top,
                            front: 0,
                            right: left + width,
                            bottom: top + height,
                            back: 1,
                        },
                        rect,
                    });
                }
            }
            Err(windows::core::Error::from_hresult(
                windows::Win32::Foundation::E_FAIL,
            ))
        }
    }

    fn run(&self, stop: &AtomicBool) -> Vec<Sample> {
        let width = (self.rect.right - self.rect.left) as usize;
        let height = (self.rect.bottom - self.rect.top) as usize;
        let mut samples = Vec::new();
        while !stop.load(Ordering::Relaxed) {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut resource: Option<IDXGIResource> = None;
            // A timeout just means nothing changed on screen; poll the stop flag.
            if unsafe {
                self.duplication
                    .AcquireNextFrame(20, &mut info, &mut resource)
            }
            .is_err()
            {
                continue;
            }
            let taken = Instant::now();
            // LastPresentTime 0: only the mouse pointer moved, no new image.
            if info.LastPresentTime != 0 {
                if let Some(texture) = resource.and_then(|r| r.cast::<ID3D11Texture2D>().ok()) {
                    if let Some(mut sample) = self.read(&texture, width, height) {
                        sample.at = taken;
                        sample.cx += self.rect.left as f64;
                        sample.cy += self.rect.top as f64;
                        samples.push(sample);
                    }
                }
            }
            let _ = unsafe { self.duplication.ReleaseFrame() };
        }
        samples
    }

    fn read(&self, texture: &ID3D11Texture2D, width: usize, height: usize) -> Option<Sample> {
        unsafe {
            self.context.CopySubresourceRegion(
                &self.staging,
                0,
                0,
                0,
                0,
                texture,
                0,
                Some(&self.area),
            );
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .ok()?;
            let stride = mapped.RowPitch as usize;
            // `height` rows of `width` BGRA pixels, `stride` bytes apart, until the Unmap.
            let pixels = std::slice::from_raw_parts(mapped.pData as *const u8, stride * height);
            let sample = measure(pixels, width, height, stride);
            self.context.Unmap(&self.staging, 0);
            sample
        }
    }
}

/// Signed milliseconds from `epoch`: the frames before the gesture starts
/// are the baseline, so they come out negative.
fn signed_ms(at: Instant, epoch: Instant) -> f64 {
    match at.checked_duration_since(epoch) {
        Some(after) => after.as_secs_f64() * 1000.0,
        None => -(epoch - at).as_secs_f64() * 1000.0,
    }
}

/// Moments of the red paper's pixels (BGRA rows). Every other pixel is
/// enough for the paper's few hundred thousand pixels and halves the cost.
fn measure(pixels: &[u8], width: usize, height: usize, stride: usize) -> Option<Sample> {
    const STEP: usize = 2;
    let (mut n, mut sx, mut sy, mut sxx, mut syy, mut sxy) = (0f64, 0f64, 0f64, 0f64, 0f64, 0f64);
    for y in (0..height).step_by(STEP) {
        let row = &pixels[y * stride..y * stride + width * 4];
        for x in (0..width).step_by(STEP) {
            let (b, g, r) = (row[x * 4], row[x * 4 + 1], row[x * 4 + 2]);
            if r > 200 && g < 70 && b < 70 {
                let (fx, fy) = (x as f64, y as f64);
                n += 1.0;
                sx += fx;
                sy += fy;
                sxx += fx * fx;
                syy += fy * fy;
                sxy += fx * fy;
            }
        }
    }
    if n < 100.0 {
        return None;
    }
    let (cx, cy) = (sx / n, sy / n);
    let mu20 = sxx / n - cx * cx;
    let mu02 = syy / n - cy * cy;
    let mu11 = sxy / n - cx * cy;
    let angle = 0.5 * (2.0 * mu11).atan2(mu20 - mu02);
    Some(Sample {
        at: Instant::now(),
        t_ms: 0.0,
        area: n * (STEP * STEP) as f64,
        cx,
        cy,
        angle_deg: angle.to_degrees(),
    })
}

/// Collapses repeats (the grabber outruns CSP's repaint) into the frames CSP
/// actually drew, then reports each metric's per-frame change and the largest
/// change against the median one: a jump stands out as a high ratio.
pub fn report(samples: &[Sample], csv: &std::path::Path) {
    let mut frames: Vec<Sample> = Vec::new();
    for s in samples {
        let same = frames.last().is_some_and(|f| {
            (f.area - s.area).abs() < 1.0
                && (f.cx - s.cx).abs() < 0.05
                && (f.cy - s.cy).abs() < 0.05
        });
        if !same {
            frames.push(*s);
        }
    }
    let mut text = String::from("t_ms,area,cx,cy,angle_deg\n");
    for f in &frames {
        text += &format!(
            "{:.1},{:.0},{:.2},{:.2},{:.3}\n",
            f.t_ms, f.area, f.cx, f.cy, f.angle_deg
        );
    }
    if let Some(dir) = csv.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(csv, text);
    eprintln!(
        "watch: {} grabs, {} distinct frames -> {}",
        samples.len(),
        frames.len(),
        csv.display()
    );
    if frames.len() < 3 {
        eprintln!("watch: too few frames; is the red paper inside the watched area?");
        return;
    }
    // Per drawn frame: how far the centroid moved, how much the scale
    // (square root of the area) changed in percent, and how far the paper turned.
    let step = |name: &str, a: &Sample, b: &Sample| match name {
        "pan px" => (b.cx - a.cx).hypot(b.cy - a.cy),
        "zoom %" => (b.area.sqrt() / a.area.sqrt() - 1.0).abs() * 100.0,
        _ => {
            let d = (b.angle_deg - a.angle_deg).abs();
            // The principal axis is only defined modulo 180 degrees.
            d.min(180.0 - d)
        }
    };
    for name in ["pan px", "zoom %", "angle"] {
        let steps: Vec<(f64, f64)> = frames
            .windows(2)
            .map(|w| (w[1].t_ms, step(name, &w[0], &w[1])))
            .collect();
        let mut moving: Vec<f64> = steps.iter().map(|s| s.1).filter(|d| *d > 1e-6).collect();
        if moving.is_empty() {
            eprintln!("watch: {name:<6} no change");
            continue;
        }
        moving.sort_by(f64::total_cmp);
        let median = moving[moving.len() / 2];
        let (t_max, max) = steps
            .iter()
            .copied()
            .fold((0.0, 0.0), |a, s| if s.1 > a.1 { s } else { a });
        eprintln!(
            "watch: {name:<6} median step {median:.3}, largest {max:.3} at {t_max:.0} ms (x{:.1})",
            max / median
        );
    }
}
