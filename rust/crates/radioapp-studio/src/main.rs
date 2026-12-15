#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod engine;
mod state;
mod theme;
mod views;
mod widgets;

use egui::{Key, Modifiers, RichText, ViewportCommand};
use radioapp_core::models::AppVersionInfo;
use std::time::Duration;

use crate::state::{StudioState, WorkspaceTab};
use crate::theme::{apply_studio_theme, BG_PANEL, TEXT_MUTED};
use crate::views::{
    render_console_view, render_library_view, render_schedule_view, render_settings_view,
    render_top_bar,
};

struct RadioAppStudio {
    state: StudioState,
    theme_applied: bool,
}

impl RadioAppStudio {
    fn new() -> Self {
        Self {
            state: StudioState::initialize(),
            theme_applied: false,
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }
        ctx.input(|i| {
            if i.key_pressed(Key::Space) {
                self.state.toggle_play_pause();
            }
            if i.modifiers.ctrl && i.key_pressed(Key::ArrowRight) {
                self.state.smooth_mix_next();
            }
            if i.modifiers.ctrl && i.key_pressed(Key::M) {
                self.state.settings.local_monitor_muted = !self.state.settings.local_monitor_muted;
                self.state.engine.set_monitor_state(
                    self.state.settings.local_monitor_volume,
                    self.state.settings.local_monitor_muted,
                );
            }
            if i.modifiers.ctrl && i.key_pressed(Key::Num1) {
                self.state.active_tab = WorkspaceTab::Console;
            }
            if i.modifiers.ctrl && i.key_pressed(Key::Num2) {
                self.state.active_tab = WorkspaceTab::Library;
            }
            if i.modifiers.ctrl && i.key_pressed(Key::Num3) {
                self.state.active_tab = WorkspaceTab::Schedule;
            }
            if i.modifiers.ctrl && i.key_pressed(Key::Num4) {
                self.state.active_tab = WorkspaceTab::Settings;
            }
            if i.modifiers == Modifiers::NONE {
                let f_keys = [
                    Key::F1,
                    Key::F2,
                    Key::F3,
                    Key::F4,
                    Key::F5,
                    Key::F6,
                    Key::F7,
                    Key::F8,
                ];
                for (slot, key) in f_keys.iter().enumerate() {
                    if i.key_pressed(*key) {
                        self.state.trigger_cart_pad(slot);
                    }
                }
            }
        });
    }
}

impl eframe::App for RadioAppStudio {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.theme_applied {
            apply_studio_theme(ctx);
            self.theme_applied = true;
        }

        self.state.update_per_frame();
        self.handle_shortcuts(ctx);

        if self.state.request_exit_for_update {
            ctx.send_viewport_cmd(ViewportCommand::Close);
            return;
        }

        // Smooth 30fps+ studio metering & timecode refresh
        ctx.request_repaint_after(Duration::from_millis(33));

        egui::TopBottomPanel::top("studio_top_bar")
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                render_top_bar(ui, &mut self.state);
            });

        egui::TopBottomPanel::bottom("studio_status_bar")
            .frame(
                egui::Frame::new()
                    .fill(BG_PANEL)
                    .inner_margin(egui::Margin::symmetric(12, 4)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&self.state.status_banner).size(11.0).color(TEXT_MUTED));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{}  •  {}",
                                self.state.engine.clock_status_text(),
                                AppVersionInfo::MANUFACTURER
                            ))
                            .size(10.5)
                            .color(TEXT_MUTED),
                        );
                    });
                });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| match self.state.active_tab {
                WorkspaceTab::Console => render_console_view(ui, &mut self.state),
                WorkspaceTab::Library => render_library_view(ui, &mut self.state),
                WorkspaceTab::Schedule => render_schedule_view(ui, &mut self.state),
                WorkspaceTab::Settings => render_settings_view(ui, &mut self.state),
            });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.state.persist_queue_now();
        self.state.engine.streaming.disconnect();
        self.state.engine.stop();
    }
}

fn default_wgpu_backends() -> eframe::wgpu::Backends {
    use eframe::wgpu;
    #[cfg(target_os = "windows")]
    let fallback = wgpu::Backends::DX12 | wgpu::Backends::VULKAN;
    #[cfg(not(target_os = "windows"))]
    let fallback = wgpu::Backends::VULKAN | wgpu::Backends::GL;

    wgpu::Backends::from_env().unwrap_or(fallback)
}

fn build_wgpu_options() -> eframe::egui_wgpu::WgpuConfiguration {
    use eframe::wgpu;
    use std::sync::Arc;

    let backends = default_wgpu_backends();

    eframe::egui_wgpu::WgpuConfiguration {
        wgpu_setup: eframe::egui_wgpu::WgpuSetup::CreateNew(
            eframe::egui_wgpu::WgpuSetupCreateNew {
                instance_descriptor: wgpu::InstanceDescriptor {
                    backends,
                    flags: wgpu::InstanceFlags::from_build_config().with_env(),
                    backend_options: wgpu::BackendOptions::from_env_or_default(),
                },
                power_preference: wgpu::PowerPreference::from_env()
                    .unwrap_or(wgpu::PowerPreference::HighPerformance),
                native_adapter_selector: Some(Arc::new(|adapters, surface| {
                    let score = |adapter: &wgpu::Adapter| -> i32 {
                        let info = adapter.get_info();
                        let backend_bonus = match info.backend {
                            wgpu::Backend::Dx12 | wgpu::Backend::Vulkan | wgpu::Backend::Metal => {
                                20
                            }
                            wgpu::Backend::Gl => 5,
                            _ => 0,
                        };
                        let device_score = match info.device_type {
                            wgpu::DeviceType::DiscreteGpu => 100,
                            wgpu::DeviceType::IntegratedGpu => 90,
                            wgpu::DeviceType::VirtualGpu => 80,
                            // Microsoft Basic Render Driver (DX12 WARP) / Mesa llvmpipe:
                            // guarantees RadioApp launches on Windows Cloud VMs & RDP sessions!
                            wgpu::DeviceType::Cpu => 50,
                            wgpu::DeviceType::Other => 40,
                        };
                        device_score + backend_bonus
                    };

                    for adapter in adapters {
                        let info = adapter.get_info();
                        let compatible = surface.is_none_or(|s| adapter.is_surface_supported(s));
                        radioapp_core::services::log::log_info(
                            "GRAPHICS",
                            &format!(
                                "Adapter: '{}' ({:?}, {:?}, compatible={})",
                                info.name, info.device_type, info.backend, compatible
                            ),
                        );
                    }

                    let chosen = adapters
                        .iter()
                        .filter(|a| surface.is_none_or(|s| a.is_surface_supported(s)))
                        .max_by_key(|a| score(a))
                        .or_else(|| adapters.iter().max_by_key(|a| score(a)))
                        .cloned();

                    match chosen {
                        Some(adapter) => {
                            let info = adapter.get_info();
                            radioapp_core::services::log::log_info(
                                "GRAPHICS",
                                &format!(
                                    "Selected WGPU adapter: '{}' ({:?}, {:?})",
                                    info.name, info.device_type, info.backend
                                ),
                            );
                            Ok(adapter)
                        }
                        None => Err(
                            "No compatible DirectX 12, Vulkan, OpenGL, or software (WARP) graphics adapter was found."
                                .to_string(),
                        ),
                    }
                })),
                device_descriptor: Arc::new(|adapter| {
                    let limits = wgpu::Limits::downlevel_webgl2_defaults()
                        .using_resolution(adapter.limits());
                    wgpu::DeviceDescriptor {
                        label: Some("RadioApp Studio WGPU Device"),
                        required_features: wgpu::Features::default(),
                        required_limits: limits,
                        memory_hints: wgpu::MemoryHints::default(),
                    }
                }),
                trace_path: std::env::var("WGPU_TRACE").ok().map(std::path::PathBuf::from),
            },
        ),
        ..Default::default()
    }
}

fn select_renderer() -> eframe::Renderer {
    if let Ok(pref) = std::env::var("RADIOAPP_RENDERER") {
        match pref.trim().to_ascii_lowercase().as_str() {
            "glow" | "opengl" => return eframe::Renderer::Glow,
            "wgpu" | "dx12" | "vulkan" => return eframe::Renderer::Wgpu,
            _ => {}
        }
    }

    // Windows 11 Cloud VMs & RDP sessions only expose OpenGL 1.1 (GDI Generic),
    // which causes egui_glow to fail. WGPU uses DirectX 12 hardware OR Microsoft's
    // built-in WARP software rasterizer, working everywhere on Windows 10/11.
    #[cfg(target_os = "windows")]
    {
        eframe::Renderer::Wgpu
    }
    #[cfg(not(target_os = "windows"))]
    {
        eframe::Renderer::Glow
    }
}

fn main() {
    std::panic::set_hook(Box::new(|info| {
        let msg = format!("RadioApp Studio encountered an unexpected error:\n{info}");
        radioapp_core::services::log::log_error("CRASH", &msg);
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("RadioApp Studio — Startup / Runtime Error")
            .set_description(&format!(
                "{msg}\n\nLog folder: {}",
                radioapp_core::services::log::logs_folder().display()
            ))
            .show();
    }));

    let renderer = select_renderer();
    radioapp_core::services::log::log_info(
        "STARTUP",
        &format!(
            "Launching {} (renderer={})",
            AppVersionInfo::DISPLAY_TITLE,
            renderer
        ),
    );

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(AppVersionInfo::DISPLAY_TITLE)
            .with_inner_size([1420.0, 860.0])
            .with_min_inner_size([1060.0, 700.0]),
        renderer,
        wgpu_options: build_wgpu_options(),
        ..Default::default()
    };

    if let Err(err) = eframe::run_native(
        AppVersionInfo::PRODUCT_NAME,
        options,
        Box::new(|_cc| Ok(Box::new(RadioAppStudio::new()))),
    ) {
        let msg = format!("Failed to initialize RadioApp Studio window/graphics:\n{err}");
        radioapp_core::services::log::log_error("STARTUP", &msg);
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("RadioApp Studio — Launch Failed")
            .set_description(&format!(
                "{msg}\n\nLog folder: {}",
                radioapp_core::services::log::logs_folder().display()
            ))
            .show();
    }
}

#[cfg(all(test, target_os = "windows"))]
mod windows_graphics_tests {
    use super::*;
    use std::future::Future;
    use std::pin::Pin;
    use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};

    fn block_on<F: Future>(mut fut: F) -> F::Output {
        fn clone(_: *const ()) -> RawWaker {
            RawWaker::new(std::ptr::null(), &VTABLE)
        }
        fn noop(_: *const ()) {}
        static VTABLE: RawWakerVTable = RawWakerVTable::new(clone, noop, noop, noop);
        let waker = unsafe { Waker::from_raw(RawWaker::new(std::ptr::null(), &VTABLE)) };
        let mut cx = Context::from_waker(&waker);
        let mut fut = unsafe { Pin::new_unchecked(&mut fut) };
        loop {
            match fut.as_mut().poll(&mut cx) {
                Poll::Ready(out) => return out,
                Poll::Pending => std::thread::yield_now(),
            }
        }
    }

    #[test]
    fn windows_dx12_or_warp_adapter_and_device_initialize_cleanly() {
        let cfg = build_wgpu_options();
        let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = cfg.wgpu_setup else {
            panic!("Expected WgpuSetup::CreateNew");
        };
        let instance = eframe::wgpu::Instance::new(&setup.instance_descriptor);
        let adapters = instance.enumerate_adapters(setup.instance_descriptor.backends);
        assert!(
            !adapters.is_empty(),
            "Expected at least one DX12/WARP adapter on Windows (got 0 — is wgpu/dx12 enabled?)"
        );
        let selector = setup.native_adapter_selector.expect("adapter selector");
        let adapter = selector(&adapters, None).expect("adapter selection failed");
        let info = adapter.get_info();
        eprintln!(
            "CI verified Windows WGPU adapter: '{}' ({:?}, {:?})",
            info.name, info.device_type, info.backend
        );
        let desc = (setup.device_descriptor)(&adapter);
        let (_device, _queue) = block_on(adapter.request_device(&desc, None))
            .expect("Failed to create WGPU device on Windows DX12/WARP adapter");
    }
}



