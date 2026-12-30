//! One texture and one uniform buffer per open monitor. Only the shader worker
//! can block on compilation. The UI thread publishes completed draws directly.
use super::{Preview, layer};
use bae_gpu::viewport::{ViewportTextureId, ViewportTextureRegistry};
use bae_gpu::{GpuContext, draws, wgpu};
use std::sync::Arc;
use std::thread::JoinHandle;

const NAME: &str = "bae.node_graph.monitor";
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
type Pipeline = Result<wgpu::RenderPipeline, String>;

struct Job {
    shader: Arc<str>,
    work: JoinHandle<Pipeline>,
}

pub(super) struct Gpu {
    pub(super) context: Arc<GpuContext>,
    pub(super) registry: Arc<ViewportTextureRegistry>,
    slot: ViewportTextureId,
    layout: wgpu::BindGroupLayout,
    uniforms: wgpu::Buffer,
    constants: Vec<[[u8; 4]; 4]>,
    image_coords: Option<wgpu::Buffer>,
    group: Option<wgpu::BindGroup>,
    job: Option<Job>,
    current: Option<(Arc<str>, Pipeline)>,
    view: Option<wgpu::TextureView>,
    last: Option<Frame>,
}

#[derive(PartialEq)]
struct Frame {
    revision: u64,
    layer: Option<u64>,
    size: [u32; 2],
    seconds: f32,
    stopped: u64,
}

impl Drop for Gpu {
    fn drop(&mut self) {
        self.registry.remove(self.slot);
    }
}

impl Gpu {
    pub(super) fn new(
        context: Arc<GpuContext>,
        registry: Arc<ViewportTextureRegistry>,
        texture: bool,
    ) -> Self {
        let device = context.device();
        let uniform = |binding, bytes| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: wgpu::BufferSize::new(bytes),
            },
            count: None,
        };
        let entries = [
            uniform(0, Preview::UNIFORM_BYTES as u64),
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            uniform(2, 48),
        ];
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(NAME),
            entries: &entries[..if texture { 3 } else { 1 }],
        });
        let buffer = |size| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(NAME),
                size,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let uniforms = buffer(Preview::UNIFORM_BYTES as u64);
        let image_coords = texture.then(|| buffer(48));
        let slot = registry.create(NAME);
        Self {
            context,
            registry,
            slot,
            layout,
            uniforms,
            constants: Vec::new(),
            image_coords,
            group: None,
            job: None,
            current: None,
            view: None,
            last: None,
        }
    }

    pub(super) fn handle(&self) -> Option<u64> {
        self.registry.display_handle(self.slot)
    }

    pub(super) fn textured(&self) -> bool {
        self.image_coords.is_some()
    }

    fn bind(&self, source: Option<(&layer::Frame, u32)>) -> Result<wgpu::BindGroup, String> {
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: self.uniforms.as_entire_binding(),
        }];
        if let Some(buffer) = &self.image_coords {
            let (frame, divisor) = source.ok_or("Missing layer frame")?;
            let image = frame.image.as_ref().ok_or("Missing layer texture")?;
            let data = frame.coords(image, divisor).map(f32::to_le_bytes);
            self.context
                .queue()
                .write_buffer(buffer, 0, data.as_flattened());
            entries.extend([
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&image.view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: buffer.as_entire_binding(),
                },
            ]);
        }
        Ok(self
            .context
            .device()
            .create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(NAME),
                layout: &self.layout,
                entries: &entries,
            }))
    }

    // Keep at most one job in flight. The caller supplies the newest draft
    // each frame, so intermediate keystrokes never queue behind a slow driver.
    fn prepare(&mut self, shader: &str) -> Result<bool, String> {
        if self.job.as_ref().is_some_and(|job| job.work.is_finished()) {
            let job = self.job.take().unwrap();
            let result = job
                .work
                .join()
                .unwrap_or_else(|_| Err("GPU compiler stopped".into()));
            if &*job.shader == shader {
                self.current = Some((job.shader, result));
            }
        }
        if let Some((code, result)) = &self.current
            && &**code == shader
        {
            return result.as_ref().map(|_| true).map_err(Clone::clone);
        }
        if self.job.is_none() {
            let device = self.context.device().clone();
            let layout = self.layout.clone();
            let shader: Arc<str> = shader.into();
            let source = shader.clone();
            let work = std::thread::Builder::new()
                .name("bae-graph-preview".into())
                .spawn(move || {
                    draws::pipeline(
                        &device,
                        NAME,
                        || {
                            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                                label: Some(NAME),
                                source: wgpu::ShaderSource::Wgsl((&*source).into()),
                            })
                        },
                        &layout,
                        &[],
                        FORMAT,
                    )
                    .map_err(|e| e.to_string())
                })
                .map_err(|e| e.to_string())?;
            self.job = Some(Job { shader, work });
        }
        Ok(false)
    }

    /// False while compiling. Neither errors nor obsolete results touch the
    /// last frame, including when the resolution changed during compilation.
    pub(super) fn draw(
        &mut self,
        graph: &Preview,
        revision: u64,
        size: [u32; 2],
        seconds: f32,
        source: Option<(&layer::Frame, u32)>,
    ) -> Result<bool, String> {
        let next = Frame {
            revision,
            layer: source.map(|(f, _)| f.revision),
            size,
            seconds: if graph.timed { seconds } else { 0. },
            stopped: bae_gpu::stopped_submissions(),
        };
        if self.last.as_ref() == Some(&next) {
            return Ok(true);
        }
        if !self.prepare(&graph.shader)? {
            return Ok(false);
        }
        let Some((_, Ok(pipeline))) = &self.current else {
            unreachable!()
        };
        let device = self.context.device();
        let queue = self.context.queue();
        let resize = self.last.as_ref().is_none_or(|f| f.size != size);
        let changed = self
            .last
            .as_ref()
            .is_none_or(|f| f.layer != next.layer || f.stopped != next.stopped || resize);
        if self.group.is_none() || (self.textured() && changed) {
            self.group = Some(self.bind(source)?);
        }
        if resize {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(NAME),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            self.view = Some(texture.create_view(&Default::default()));
        }
        let view = self.view.as_ref().unwrap();
        let mut header = Preview::frame(size, next.seconds);
        if let Some((frame, divisor)) = source {
            header[4..6].fill(1. / divisor as f32);
            header[6] = frame.seconds;
            header[7] = frame.fps;
            if changed || self.last.as_ref().is_none_or(|f| f.revision != revision) {
                let data = frame.parameters(graph).map(|row| row.map(f32::to_le_bytes));
                queue.write_buffer(&self.uniforms, 32, data.as_flattened().as_flattened());
            }
        }
        let header = header.map(f32::to_le_bytes);
        queue.write_buffer(&self.uniforms, 0, header.as_flattened());
        if (changed && (!graph.controls.is_empty() || graph.plan.camera))
            || self
                .last
                .as_ref()
                .is_none_or(|f| f.revision != revision || f.stopped != next.stopped)
        {
            let start = if source.is_some() { 6 } else { 0 };
            self.constants.clear();
            self.constants.extend(
                graph.values[start..]
                    .iter()
                    .map(|row| row.map(f32::to_le_bytes)),
            );
            if graph.plan.camera
                && let Some((frame, _)) = source
            {
                let camera = frame.camera.as_ref().ok_or("Camera unavailable")?;
                for (i, row) in camera.iter().enumerate() {
                    self.constants[super::image_graph::camera::SLOT + i - start] =
                        row.map(f32::to_le_bytes);
                }
            }
            if let Some(effect) = source.and_then(|(f, _)| f.effect.as_ref()) {
                for control in &graph.controls {
                    let value =
                        super::image_graph::uniform_value(control, effect.param(control.id));
                    self.constants[control.slot] = value.map(f32::to_le_bytes);
                }
            }
            if !self.constants.is_empty() {
                let data = self.constants.as_flattened().as_flattened();
                queue.write_buffer(&self.uniforms, 32 + 16 * start as u64, data);
            }
        }
        let mut encoder = device.create_command_encoder(&Default::default());
        draws::draw(
            &mut encoder,
            NAME,
            pipeline,
            self.group.as_ref().unwrap(),
            &[],
            view,
            size,
        );
        queue.submit([encoder.finish()]);
        if resize {
            self.registry
                .publish_view(
                    self.slot,
                    view.clone(),
                    size,
                    FORMAT,
                    wgpu::FilterMode::Linear,
                )
                .map_err(|e| e.to_string())?;
        }
        self.last = Some(next);
        Ok(true)
    }
}

#[cfg(test)]
mod checkout;

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::effect::image_graph::{
        EXAMPLE, PRISM_DIAL, PULSE_PORTS, SOLID, TIME_MIX, preview,
    };
    use std::time::{Duration, Instant};

    fn render(
        gpu: &mut Gpu,
        graph: &Preview,
        rev: u64,
        size: [u32; 2],
        time: f32,
    ) -> Result<(), String> {
        let until = Instant::now() + Duration::from_secs(15);
        while !gpu.draw(graph, rev, size, time, None)? {
            assert!(Instant::now() < until, "preview shader timed out");
            std::thread::sleep(Duration::from_millis(1));
        }
        Ok(())
    }

    fn pixels(gpu: &Gpu) -> Vec<u8> {
        bae_gpu::transfer::read_texture(&gpu.context, gpu.view.as_ref().unwrap().texture())
            .unwrap()
            .data
    }

    #[test]
    fn preview_updates_in_place_freezes_on_error_and_releases_the_slot() {
        let Some(context) = bae_gpu::testing::shared_context() else {
            return;
        };
        let registry = Arc::new(ViewportTextureRegistry::new());
        let mut gpu = Gpu::new(context, registry.clone(), false);
        let slot = gpu.slot;
        let mut solid = preview(SOLID, None).unwrap();
        render(&mut gpu, &solid, 1, Preview::SIZE, 0.).unwrap();
        let before = pixels(&gpu);
        assert_eq!(before.len(), 960 * 540 * 4);
        // 0.9 * 255 is halfway between two UNORM codes. Backends differ
        // on which neighbour is chosen on conversion to the 8-bit target.
        assert!(matches!(&before[..4], [51, 140, 229 | 230, 255]));
        let generation = registry.generation();
        solid.values[6] = [1., 0., 0., 0.5];
        assert!(gpu.draw(&solid, 2, Preview::SIZE, 0., None).unwrap());
        let red = pixels(&gpu);
        assert!(matches!(&red[..4], [127 | 128, 0, 0, 127 | 128]));
        assert_eq!(red[0], red[3]);
        assert_eq!(registry.generation(), generation);
        assert!(gpu.job.is_none());
        solid.shader.push_str("\ninvalid shader");
        assert!(render(&mut gpu, &solid, 3, [240, 135], 0.).is_err());
        assert_eq!(pixels(&gpu), red);
        assert_eq!(registry.get(slot).unwrap().size, Preview::SIZE);
        let uv = preview(EXAMPLE, Some(("uv", "value"))).unwrap();
        render(&mut gpu, &uv, 4, [480, 270], 0.).unwrap();
        let center = (135 * 480 + 240) * 4;
        assert_eq!(&pixels(&gpu)[center..center + 4], &[128, 128, 0, 255]);
        let animated = preview(TIME_MIX, None).unwrap();
        render(&mut gpu, &animated, 5, [240, 135], 0.).unwrap();
        let first = pixels(&gpu);
        assert_eq!(first.len(), 240 * 135 * 4);
        assert!(gpu.draw(&animated, 5, [240, 135], 0.6, None).unwrap());
        assert_ne!(&first[..4], &pixels(&gpu)[..4]);
        drop(gpu);
        assert!(registry.get(slot).is_none());
    }

    #[test]
    fn wgsl_templates_draw_the_color_and_scalar_ports_independently() {
        let Some(context) = bae_gpu::testing::shared_context() else {
            return;
        };
        let mut gpu = Gpu::new(context, Arc::new(ViewportTextureRegistry::new()), false);
        for (index, bytes) in [PULSE_PORTS, PRISM_DIAL].into_iter().enumerate() {
            let rev = index as u64 * 3;
            let mask = preview(bytes, Some(("pulse", "amount"))).unwrap();
            render(&mut gpu, &mask, rev, [240, 135], 0.25).unwrap();
            let mask = pixels(&gpu);
            let mask = mask.as_chunks::<4>().0;
            assert!(
                mask.iter()
                    .all(|c| c[0] == c[1] && c[0] == c[2] && c[3] == 255)
            );
            assert!(mask.iter().any(|c| c[0] < 32));
            assert!(mask.iter().any(|c| c[0] > 223));
            let light = preview(bytes, Some(("pulse", "light"))).unwrap();
            render(&mut gpu, &light, rev + 1, [240, 135], 0.25).unwrap();
            let light = pixels(&gpu);
            assert!(light.as_chunks::<4>().0.iter().any(|c| c[0] != c[1]));
            let final_frame = preview(bytes, None).unwrap();
            render(&mut gpu, &final_frame, rev + 2, [240, 135], 0.25).unwrap();
            assert!(pixels(&gpu) != light);
        }
    }
}
