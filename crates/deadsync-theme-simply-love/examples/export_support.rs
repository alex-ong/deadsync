use deadlib_assets::AssetManager;
use deadlib_present::{compose::TextureContext, space::Metrics, texture::TextureMeta};
use deadlib_render::{
    Backend, BackendType, DrawStats, PresentModePolicy, RenderFrame, Texture, TextureHandle,
    TextureHandleMap,
};
use std::{
    cell::RefCell,
    collections::BTreeSet,
    error::Error,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

pub type Result<T> = std::result::Result<T, Box<dyn Error>>;
pub type CaptureAssets = AssetManager<Texture>;

pub const PRESETS: &[(&str, u32, u32)] = &[
    ("vga", 640, 480),
    ("svga", 800, 600),
    ("xga", 1024, 768),
    ("5-4", 1280, 1024),
    ("720p", 1280, 720),
    ("square", 640, 640),
    ("16-10", 1280, 800),
    ("ultrawide", 1280, 540),
    ("uwqhd", 1720, 720),
    ("portrait-9-16", 540, 960),
    ("portrait-10-16", 540, 960),
];

#[derive(Clone, Debug, PartialEq)]
pub struct Size {
    pub width: u32,
    pub height: u32,
    pub aspect: (u32, u32),
}

pub struct CaptureBatch {
    expected_dimensions: (u32, u32),
    render_elapsed: Duration,
    readback_elapsed: Duration,
    png_write_elapsed: Duration,
}

pub struct CaptureTimings {
    pub render: Duration,
    pub readback: Duration,
    pub png_write: Duration,
}

#[derive(Clone, Copy, Default)]
pub struct ScreenshotBackendTimings {
    pub acquire_us: u64,
    pub gpu_wait_us: u64,
    pub present_us: u64,
    pub suboptimal_frames: u32,
}

pub struct ScreenshotTimer {
    started: Instant,
    resize: Duration,
    prepare: Duration,
    render_readback: Duration,
    png_write: Duration,
}

impl ScreenshotTimer {
    pub fn new() -> Self {
        Self {
            started: Instant::now(),
            resize: Duration::ZERO,
            prepare: Duration::ZERO,
            render_readback: Duration::ZERO,
            png_write: Duration::ZERO,
        }
    }

    pub fn record_resize(&mut self, elapsed: Duration) {
        self.resize += elapsed;
    }

    pub fn record_prepare(&mut self, elapsed: Duration) {
        self.prepare += elapsed;
    }

    pub fn record_png_write(&mut self, elapsed: Duration) {
        self.png_write += elapsed;
    }

    pub fn record_captures(&mut self, captures: CaptureTimings) {
        self.render_readback += captures.render + captures.readback;
        self.png_write += captures.png_write;
    }

    pub fn report(&self, exporter: &str, size: &Size, backend: Option<ScreenshotBackendTimings>) {
        let elapsed = self.started.elapsed();
        let other = elapsed
            .saturating_sub(self.resize + self.prepare + self.render_readback + self.png_write);
        let summary = format!(
            "{exporter} resolution={} elapsed={:.2}s resize={:.2}s prepare={:.2}s render_readback={:.2}s png_write={:.2}s other={:.2}s",
            size.name(),
            elapsed.as_secs_f64(),
            self.resize.as_secs_f64(),
            self.prepare.as_secs_f64(),
            self.render_readback.as_secs_f64(),
            self.png_write.as_secs_f64(),
            other.as_secs_f64(),
        );
        if let Some(backend) = backend {
            eprintln!(
                "{summary} acquire={:.2}s gpu_wait={:.2}s present={:.2}s suboptimal={}",
                backend.acquire_us as f64 / 1_000_000.0,
                backend.gpu_wait_us as f64 / 1_000_000.0,
                backend.present_us as f64 / 1_000_000.0,
                backend.suboptimal_frames,
            );
        } else {
            eprintln!("{summary}");
        }
    }
}

impl CaptureBatch {
    pub fn new(size: &Size) -> Self {
        Self {
            expected_dimensions: (size.width, size.height),
            render_elapsed: Duration::ZERO,
            readback_elapsed: Duration::ZERO,
            png_write_elapsed: Duration::ZERO,
        }
    }

    pub fn draw(
        &mut self,
        backend: &mut Backend,
        frame: &RenderFrame,
        textures: &TextureHandleMap<Texture>,
        path: PathBuf,
    ) -> Result<DrawStats> {
        backend.request_screenshot();
        let started = Instant::now();
        let stats = backend.draw(frame, textures, false)?;
        self.render_elapsed += started.elapsed();
        let started = Instant::now();
        let image = backend.capture_frame()?;
        self.readback_elapsed += started.elapsed();
        if image.dimensions() != self.expected_dimensions {
            return Err(format!(
                "capture returned {:?}, expected {}x{}",
                image.dimensions(),
                self.expected_dimensions.0,
                self.expected_dimensions.1
            )
            .into());
        }
        let started = Instant::now();
        deadlib_image_io::save_png(&path, &image)?;
        self.png_write_elapsed += started.elapsed();
        println!("{}", path.display());
        Ok(stats)
    }

    pub fn finish(self) -> CaptureTimings {
        CaptureTimings {
            render: self.render_elapsed,
            readback: self.readback_elapsed,
            png_write: self.png_write_elapsed,
        }
    }
}

impl Size {
    pub fn from_preset(width: u32, height: u32) -> Self {
        let divisor = gcd(width, height);
        Self {
            width,
            height,
            aspect: (width / divisor, height / divisor),
        }
    }

    pub fn name(&self) -> String {
        format!(
            "{}x{}-{}x{}",
            self.width, self.height, self.aspect.0, self.aspect.1
        )
    }
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

pub struct CaptureTextures<'a> {
    assets: &'a CaptureAssets,
    keys: RefCell<BTreeSet<String>>,
}

impl<'a> CaptureTextures<'a> {
    pub fn new(assets: &'a CaptureAssets) -> Self {
        Self {
            assets,
            keys: RefCell::default(),
        }
    }

    pub fn missing_keys(self) -> Vec<String> {
        self.keys
            .into_inner()
            .into_iter()
            .filter(|key| !self.assets.has_uploaded_texture_key(key))
            .collect()
    }
}

impl TextureContext for CaptureTextures<'_> {
    fn texture_registry_generation(&self) -> u64 {
        self.assets.texture_context().revision()
    }

    fn texture_dims(&self, key: &str) -> Option<TextureMeta> {
        self.assets.texture_context().texture_dims(key)
    }

    fn sprite_sheet_dims(&self, key: &str) -> (u32, u32) {
        self.assets.texture_context().sprite_sheet_dims(key)
    }

    fn texture_handle(&self, key: &str) -> TextureHandle {
        self.keys.borrow_mut().insert(key.to_owned());
        self.assets.texture_context().texture_handle(key)
    }
}

struct Logger;

impl deadlib_log::Log for Logger {
    fn enabled(&self, level: deadlib_log::Level, _target: &str) -> bool {
        level <= deadlib_log::Level::Warn
    }

    fn log(&self, record: deadlib_log::Record<'_>) {
        if self.enabled(record.level, record.target) {
            eprintln!("{:?}: {}", record.level, record.args);
        }
    }

    fn flush(&self) {}
}

static LOGGER: Logger = Logger;

pub fn init_logger() -> Result<()> {
    deadlib_log::set_logger(&LOGGER).map_err(|error| error.to_string())?;
    deadlib_log::set_max_level(deadlib_log::LevelFilter::Warn);
    Ok(())
}

pub fn initialize_runtime(dirs: &deadsync_config::dirs::AppDirs) -> Result<()> {
    dirs.ensure_dirs_exist();
    deadsync_assets::init_paths(dirs.asset_paths(None))?;
    deadsync_config::runtime::init_paths(dirs.config_path(), dirs.judgment_palettes_path())?;
    deadsync_profile::app_runtime::init_paths(
        dirs.profiles_root(),
        dirs.default_player_options_path(),
        dirs.pad_config_path(),
    )?;
    deadsync_simfile::app_runtime::init_paths(
        deadsync_simfile::app_runtime::ScanPaths {
            song_cache: dirs.song_cache_dir(),
            extra_songs: Vec::new(),
            extra_courses: Vec::new(),
            autogen_courses: dirs.courses_dir(),
            song_movies: Vec::new(),
            random_movies: Vec::new(),
            bg_animations: Vec::new(),
        },
        |_| Ok(0.0),
    )?;
    Ok(())
}

pub fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("Simply Love crate is under the workspace crates directory")
        .to_path_buf()
}

pub fn create_backend(window: Arc<deadlib_window::window::Window>) -> Result<Backend> {
    Ok(deadlib_render::create_backend(
        BackendType::Vulkan,
        window,
        Metrics::centered(640.0, 480.0).projection(),
        false,
        PresentModePolicy::Immediate,
        false,
        true,
    )?)
}

pub fn load_texture(
    assets: &mut CaptureAssets,
    backend: &mut Backend,
    key: &str,
    model: bool,
) -> Result<()> {
    if assets.has_uploaded_texture_key(key) || assets.load_generated_texture(backend, key, None)? {
        return Ok(());
    }
    assets
        .load_texture(
            backend,
            &deadsync_assets::textures::texture_decode_job(key, model),
        )
        .map_err(|error| format!("cannot load capture texture '{key}': {error}").into())
}

pub fn load_initial_assets(assets: &mut CaptureAssets, backend: &mut Backend) -> Result<()> {
    deadsync_assets::load_initial_assets(
        assets,
        backend,
        deadsync_theme_simply_love::asset_manifest(),
    )?;
    Ok(())
}
