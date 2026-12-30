//! Desktop Slint renderer policy selection for Audionia.
//! Defaults to GPU-accelerated Skia (Direct3D 12 on Windows) with opt-in
//! software rendering via `--software` or `--low-ram`.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RendererPolicy {
    RequireSkiaD3d,
    RequireSkiaSoftware,
    ExplicitOverride(String),
}

impl RendererPolicy {
    pub fn label(&self) -> String {
        match self {
            Self::RequireSkiaD3d => "skia (winit+d3d12)".to_string(),
            Self::RequireSkiaSoftware => "skia-software (winit+cpu)".to_string(),
            Self::ExplicitOverride(spec) => format!("explicit({spec})"),
        }
    }
}

pub fn resolve_renderer_policy(args: &[String], slint_backend_env: Option<&str>) -> RendererPolicy {
    if args.iter().any(|a| a == "--software" || a == "--low-ram") {
        return RendererPolicy::RequireSkiaSoftware;
    }
    if args.iter().any(|a| a == "--d3d12" || a == "--gpu") {
        return RendererPolicy::RequireSkiaD3d;
    }
    if let Some(raw) = slint_backend_env {
        let trimmed = raw.trim().to_ascii_lowercase();
        if !trimmed.is_empty() {
            if matches!(trimmed.as_str(), "skia-software" | "winit-skia-software") {
                return RendererPolicy::RequireSkiaSoftware;
            }
            if matches!(trimmed.as_str(), "skia" | "winit-skia" | "skia-d3d12") {
                return RendererPolicy::RequireSkiaD3d;
            }
            return RendererPolicy::ExplicitOverride(trimmed);
        }
    }
    RendererPolicy::RequireSkiaD3d
}

pub fn select_desktop_backend(policy: &RendererPolicy) -> Result<(), String> {
    match policy {
        RendererPolicy::RequireSkiaD3d => {
            #[cfg(target_os = "windows")]
            let selector = slint::BackendSelector::new()
                .backend_name("winit".into())
                .renderer_name("skia".into())
                .require_d3d();

            #[cfg(not(target_os = "windows"))]
            let selector = slint::BackendSelector::new()
                .backend_name("winit".into())
                .renderer_name("skia".into());

            selector.select().map_err(|err| {
                format!(
                    "Failed to initialize Skia renderer ({}): {err}",
                    policy.label()
                )
            })
        }
        RendererPolicy::RequireSkiaSoftware => slint::BackendSelector::new()
            .backend_name("winit".into())
            .renderer_name("skia-software".into())
            .select()
            .map_err(|err| format!("Failed to initialize Skia software renderer: {err}")),
        RendererPolicy::ExplicitOverride(spec) => slint::BackendSelector::new()
            .backend_name(spec.clone())
            .select()
            .map_err(|err| format!("Failed to initialize backend override '{spec}': {err}")),
    }
}
