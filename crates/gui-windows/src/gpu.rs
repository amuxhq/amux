//! The graphics device, and what a painter keeps on it. All of it is made
//! again from nothing when the device is lost.

use std::mem::size_of;

use windows::Win32::Foundation::{HMODULE, RECT};
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCompile};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP, ID3DBlob,
};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::core::{Interface, PCSTR, Result, s};

/// One box handed to the shader; the fields are `Box`'s in `paint.hlsl`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Box {
    pub reach: [f32; 4],
    pub at: [f32; 4],
    pub radii: [f32; 4],
    pub clip: [f32; 4],
    pub clip_radii: [f32; 4],
    pub top: [u8; 4],
    pub bottom: [u8; 4],
    pub edge: [u8; 4],
    pub from: [f32; 2],
    pub border: f32,
    pub soft: f32,
    pub kind: u32,
}

const FIELDS: [(PCSTR, DXGI_FORMAT); 12] = [
    (s!("REACH"), DXGI_FORMAT_R32G32B32A32_FLOAT),
    (s!("AT"), DXGI_FORMAT_R32G32B32A32_FLOAT),
    (s!("RADII"), DXGI_FORMAT_R32G32B32A32_FLOAT),
    (s!("CLIP"), DXGI_FORMAT_R32G32B32A32_FLOAT),
    (s!("CLIP_RADII"), DXGI_FORMAT_R32G32B32A32_FLOAT),
    (s!("TOP"), DXGI_FORMAT_R8G8B8A8_UNORM),
    (s!("BOTTOM"), DXGI_FORMAT_R8G8B8A8_UNORM),
    (s!("EDGE"), DXGI_FORMAT_R8G8B8A8_UNORM),
    (s!("FROM"), DXGI_FORMAT_R32G32_FLOAT),
    (s!("BORDER"), DXGI_FORMAT_R32_FLOAT),
    (s!("SOFT"), DXGI_FORMAT_R32_FLOAT),
    (s!("KIND"), DXGI_FORMAT_R32_UINT),
];

/// The shader's `Target`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Target {
    pub offset: [f32; 2],
    pub size: [f32; 2],
    pub gamma: [f32; 4],
    pub contrast: f32,
    pub unused: [f32; 3],
}

/// The most boxes in one draw.
pub const BATCH: usize = 4096;

pub struct Gpu {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    boxes: ID3D11Buffer,
    target: ID3D11Buffer,
    layout: ID3D11InputLayout,
    vertex: ID3D11VertexShader,
    pixel: ID3D11PixelShader,
    blend: ID3D11BlendState,
    edges: ID3D11RasterizerState,
    smooth: ID3D11SamplerState,
}

fn compiled(entry: PCSTR, model: PCSTR) -> ID3DBlob {
    const SOURCE: &str = include_str!("paint.hlsl");
    let (mut code, mut said) = (None, None);
    // SAFETY: the source outlives the call, and both blobs are ours to fill.
    let done = unsafe {
        D3DCompile(
            SOURCE.as_ptr().cast(),
            SOURCE.len(),
            s!("paint.hlsl"),
            None,
            None,
            entry,
            model,
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut code,
            Some(&mut said),
        )
    };
    if let Err(error) = done {
        let said = said.map(|said| String::from_utf8_lossy(bytes(&said)).into_owned());
        panic!("paint.hlsl: {error} {}", said.unwrap_or_default());
    }
    code.expect("a compiled shader has code")
}

fn bytes(blob: &ID3DBlob) -> &[u8] {
    // SAFETY: a blob owns this many bytes for as long as it lives.
    unsafe { std::slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize()) }
}

impl Gpu {
    /// On the machine's graphics card, or with none that works, on the
    /// processor.
    pub fn new() -> Result<Self> {
        Self::on(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| Self::on(D3D_DRIVER_TYPE_WARP))
    }

    pub fn on(kind: windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE) -> Result<Self> {
        let (mut device, mut context) = (None, None);
        // SAFETY: plain creation calls; every description outlives its call.
        unsafe {
            D3D11CreateDevice(
                None,
                kind,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let device: ID3D11Device = device.expect("a device was made");
            let context: ID3D11DeviceContext = context.expect("a device has a context");
            let buffer = |size: usize, bind: D3D11_BIND_FLAG| -> Result<ID3D11Buffer> {
                let about = D3D11_BUFFER_DESC {
                    ByteWidth: size as u32,
                    Usage: D3D11_USAGE_DYNAMIC,
                    BindFlags: bind.0 as u32,
                    CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                    ..Default::default()
                };
                let mut buffer = None;
                device.CreateBuffer(&about, None, Some(&mut buffer))?;
                Ok(buffer.expect("a buffer was made"))
            };
            let code = compiled(s!("vertex"), s!("vs_5_0"));
            let fields = FIELDS.map(|(name, format)| D3D11_INPUT_ELEMENT_DESC {
                SemanticName: name,
                Format: format,
                AlignedByteOffset: D3D11_APPEND_ALIGNED_ELEMENT,
                InputSlotClass: D3D11_INPUT_PER_INSTANCE_DATA,
                InstanceDataStepRate: 1,
                ..Default::default()
            });
            let (mut layout, mut vertex, mut pixel) = (None, None, None);
            device.CreateInputLayout(&fields, bytes(&code), Some(&mut layout))?;
            device.CreateVertexShader(bytes(&code), None, Some(&mut vertex))?;
            let code = compiled(s!("pixel"), s!("ps_5_0"));
            device.CreatePixelShader(bytes(&code), None, Some(&mut pixel))?;
            let mut about = D3D11_BLEND_DESC::default();
            about.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            let mut blend = None;
            device.CreateBlendState(&about, Some(&mut blend))?;
            let about = D3D11_RASTERIZER_DESC {
                FillMode: D3D11_FILL_SOLID,
                CullMode: D3D11_CULL_NONE,
                ScissorEnable: true.into(),
                DepthClipEnable: true.into(),
                ..Default::default()
            };
            let mut edges = None;
            device.CreateRasterizerState(&about, Some(&mut edges))?;
            let about = D3D11_SAMPLER_DESC {
                Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                MaxLOD: D3D11_FLOAT32_MAX,
                ..Default::default()
            };
            let mut smooth = None;
            device.CreateSamplerState(&about, Some(&mut smooth))?;
            const MADE: &str = "what a device makes without an error is there";
            Ok(Self {
                boxes: buffer(BATCH * size_of::<Box>(), D3D11_BIND_VERTEX_BUFFER)?,
                target: buffer(size_of::<Target>(), D3D11_BIND_CONSTANT_BUFFER)?,
                layout: layout.expect(MADE),
                vertex: vertex.expect(MADE),
                pixel: pixel.expect(MADE),
                blend: blend.expect(MADE),
                edges: edges.expect(MADE),
                smooth: smooth.expect(MADE),
                device,
                context,
            })
        }
    }

    pub fn dxgi(&self) -> IDXGIDevice {
        self.device.cast().expect("a Direct3D device is a DXGI one")
    }

    /// Whether it still works.
    pub fn lost(&self) -> bool {
        // SAFETY: asks the device how it is.
        unsafe { self.device.GetDeviceRemovedReason() }.is_err()
    }

    fn fill<T: Copy>(&self, buffer: &ID3D11Buffer, with: &[T]) -> Result<()> {
        // SAFETY: the buffers are made for the most that is ever put in them,
        // and nothing reads the mapped memory before it is given back.
        unsafe {
            let mut room = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut room))?;
            std::ptr::copy_nonoverlapping(with.as_ptr(), room.pData.cast(), with.len());
            self.context.Unmap(buffer, 0);
        }
        Ok(())
    }

    /// Draws into this texture from here on, within `within` of it.
    pub fn aim(
        &self,
        texture: &ID3D11Texture2D,
        within: RECT,
        target: Target,
        clear: [f32; 4],
    ) -> Result<()> {
        // SAFETY: the texture is this device's; the state set is all ours.
        unsafe {
            let mut view = None;
            self.device
                .CreateRenderTargetView(texture, None, Some(&mut view))?;
            let mut about = D3D11_TEXTURE2D_DESC::default();
            texture.GetDesc(&mut about);
            let size = [about.Width as f32, about.Height as f32];
            self.fill(&self.target, &[Target { size, ..target }])?;
            let context = &self.context;
            context.OMSetRenderTargets(Some(std::slice::from_ref(&view)), None);
            context.RSSetViewports(Some(&[D3D11_VIEWPORT {
                Width: size[0],
                Height: size[1],
                MaxDepth: 1.0,
                ..Default::default()
            }]));
            context.RSSetScissorRects(Some(&[within]));
            context.RSSetState(&self.edges);
            // The texture may hold other windows' surfaces beside this one,
            // so only its own part is cleared.
            let context: ID3D11DeviceContext1 = context.cast()?;
            context.ClearView(
                view.as_ref().expect("a view was made"),
                &clear,
                Some(&[within]),
            );
        }
        Ok(())
    }

    /// Draws these boxes, at most [`BATCH`] of them.
    pub fn draw(
        &self,
        boxes: &[Box],
        glyphs: &ID3D11ShaderResourceView,
        picture: Option<&ID3D11ShaderResourceView>,
    ) -> Result<()> {
        self.fill(&self.boxes, boxes)?;
        let context = &self.context;
        // SAFETY: everything bound is this device's and outlives the draw.
        unsafe {
            let (stride, start) = (size_of::<Box>() as u32, 0);
            let buffer = Some(self.boxes.clone());
            context.IASetInputLayout(&self.layout);
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            context.IASetVertexBuffers(0, 1, Some(&buffer), Some(&stride), Some(&start));
            context.VSSetShader(&self.vertex, None);
            context.PSSetShader(&self.pixel, None);
            let target = [Some(self.target.clone())];
            context.VSSetConstantBuffers(0, Some(&target));
            context.PSSetConstantBuffers(0, Some(&target));
            context.PSSetShaderResources(0, Some(&[Some(glyphs.clone()), picture.cloned()]));
            context.PSSetSamplers(0, Some(&[Some(self.smooth.clone())]));
            context.OMSetBlendState(&self.blend, None, u32::MAX);
            context.DrawInstanced(4, boxes.len() as u32, 0, 0);
        }
        Ok(())
    }

    /// A texture to read from, filled or to be drawn into.
    pub fn texture(
        &self,
        size: [u32; 2],
        format: DXGI_FORMAT,
        filled: Option<&[u8]>,
    ) -> Result<(ID3D11Texture2D, ID3D11ShaderResourceView)> {
        let mut bind = D3D11_BIND_SHADER_RESOURCE.0 as u32;
        if filled.is_none() {
            bind |= D3D11_BIND_RENDER_TARGET.0 as u32;
        }
        let about = D3D11_TEXTURE2D_DESC {
            Width: size[0],
            Height: size[1],
            MipLevels: 1,
            ArraySize: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BindFlags: bind,
            ..Default::default()
        };
        let row = filled.map_or(0, |data| data.len() as u32 / size[1]);
        let data = filled.map(|data| D3D11_SUBRESOURCE_DATA {
            pSysMem: data.as_ptr().cast(),
            SysMemPitch: row,
            ..Default::default()
        });
        let (mut texture, mut view) = (None, None);
        // SAFETY: the data holds `size[1]` rows of `row` bytes.
        unsafe {
            let data = data.as_ref().map(|data| data as *const _);
            self.device
                .CreateTexture2D(&about, data, Some(&mut texture))?;
            let texture = texture.expect("a texture was made");
            self.device
                .CreateShaderResourceView(&texture, None, Some(&mut view))?;
            Ok((texture, view.expect("a view was made")))
        }
    }
}
