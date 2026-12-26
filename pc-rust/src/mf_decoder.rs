//! Decodificador de video H.264 / H.265 (HEVC) vía Windows Media Foundation.
//!
//! Usa el MFT nativo de Windows (`CLSID_CMSH264DecoderMFT` para H.264 y `MFTEnumEx` para HEVC)
//! con salida NV12 convertida directamente a `YuvFrame` (I420). Con cualquier placa (AMD, Intel o
//! NVIDIA) le pasa un dispositivo Direct3D 11 y el MFT decodifica en la GPU; si la placa no puede o
//! falla en el camino, sigue el mismo MFT por procesador. Es el único decodificador
//! de H.264 / H.265 de la app: no se distribuye ningún códec propio (patentes). Si Windows no lo
//! tiene (ediciones N sin Media Feature Pack), la cámara solo funciona en JPEG.
//! `mfplat.dll` se enlaza con carga diferida (`build.rs`): no llamar a nada suyo antes de `new`.

#[cfg(windows)]
mod imp {
    use std::ptr;

    use windows::core::{Interface, GUID};
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
    use windows::Win32::Graphics::Direct3D11::{
        D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D,
        D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ,
        D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    };
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_NV12, DXGI_SAMPLE_DESC};
    use windows::Win32::Media::MediaFoundation::{
        IMFActivate, IMFDXGIBuffer, IMFDXGIDeviceManager, IMFMediaBuffer, IMFMediaType, IMFSample, IMFTransform,
        MFCreateDXGIDeviceManager, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample, MFStartup, MFTEnumEx,
        MFMediaType_Video, MFVideoFormat_H264, MFVideoFormat_HEVC, MFVideoFormat_NV12,
        MFT_CATEGORY_VIDEO_DECODER, MFT_ENUM_FLAG_SORTANDFILTER,
        MFT_ENUM_FLAG_SYNCMFT, MFT_MESSAGE_COMMAND_FLUSH, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
        MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_MESSAGE_SET_D3D_MANAGER, MFT_OUTPUT_DATA_BUFFER, MFT_OUTPUT_STREAM_INFO,
        MFT_REGISTER_TYPE_INFO, MF_E_TRANSFORM_NEED_MORE_INPUT, MF_E_TRANSFORM_STREAM_CHANGE,
        MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_MINIMUM_DISPLAY_APERTURE,
        MF_MT_SUBTYPE, MF_MT_VIDEO_NOMINAL_RANGE, MF_MT_YUV_MATRIX, MF_SA_D3D11_AWARE, MF_VERSION, MFNominalRange_0_255, MFSTARTUP_LITE,
        MFVideoTransferMatrix_BT601, MFVideoTransferMatrix_BT709, MFVideoTransferMatrix_SMPTE240M,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
    };

    use crate::scaler::YuvColor;
    use crate::video::YuvFrame;

    /// Sin la DLL, la primera llamada con carga diferida cerraría la app: se comprueba antes.
    fn load_mfplat() -> Result<(), String> {
        use windows::Win32::System::LibraryLoader::{LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32};
        unsafe { LoadLibraryExW(windows::core::w!("mfplat.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }
            .map(drop)
            .map_err(|e| format!("mfplat.dll: {e}"))
    }

    // CLSID_CMSH264DecoderMFT = {62CE7E72-4C71-4D20-B15D-452831A87D9D}
    const CLSID_MS_H264_DECODER: GUID = GUID::from_u128(0x62ce7e72_4c71_4d20_b15d_452831a87d9d);
    // MF_LOW_LATENCY = {9C27891A-ED7A-40E1-88E8-B22727A024EE}
    const MF_LOW_LATENCY_GUID: GUID = GUID::from_u128(0x9c27891a_ed7a_40e1_88e8_b22727a024ee);

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum MfCodec {
        H264,
        Hevc,
    }

    /// Paquetes seguidos sin ningún cuadro antes de dar por perdida la decodificación por GPU.
    const GPU_PATIENCE: u32 = 30;

    /// Dispositivo Direct3D 11 de la placa principal, sea de la marca que sea.
    struct Gpu {
        device: ID3D11Device,
        context: ID3D11DeviceContext,
        manager: IMFDXGIDeviceManager,
        /// Textura legible por el procesador, con el tamaño de la última.
        staging: Option<(ID3D11Texture2D, u32, u32)>,
    }

    impl Gpu {
        unsafe fn new() -> windows::core::Result<Self> {
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let missing = || windows::core::Error::from(windows::Win32::Foundation::E_POINTER);
            let device: ID3D11Device = device.ok_or_else(missing)?;
            let context: ID3D11DeviceContext = context.ok_or_else(missing)?;
            // El MFT usa el mismo dispositivo desde sus propios hilos
            let _ = context.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true);
            let (mut token, mut manager) = (0u32, None);
            MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
            let manager: IMFDXGIDeviceManager = manager.ok_or_else(missing)?;
            manager.ResetDevice(&device, token)?;
            Ok(Self { device, context, manager, staging: None })
        }

        /// Trae el cuadro de la placa a memoria.
        unsafe fn read(&mut self, buf: &IMFDXGIBuffer, visible: (usize, usize), out: &mut YuvFrame) -> Result<(), String> {
            let fail = |e: windows::core::Error| format!("leer de la GPU: {e}");
            let mut raw = ptr::null_mut();
            buf.GetResource(&ID3D11Texture2D::IID, &mut raw).map_err(fail)?;
            let texture = ID3D11Texture2D::from_raw(raw);
            let index = buf.GetSubresourceIndex().map_err(fail)?;
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            texture.GetDesc(&mut desc);
            if desc.Format != DXGI_FORMAT_NV12 {
                return Err("la GPU no entregó NV12".to_string());
            }
            let (w, h) = (desc.Width, desc.Height);
            if self.staging.as_ref().map(|s| (s.1, s.2)) != Some((w, h)) {
                let staging_desc = D3D11_TEXTURE2D_DESC {
                    Width: w,
                    Height: h,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_NV12,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Usage: D3D11_USAGE_STAGING,
                    BindFlags: 0,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    MiscFlags: 0,
                };
                let mut created = None;
                self.device.CreateTexture2D(&staging_desc, None, Some(&mut created)).map_err(fail)?;
                self.staging = created.map(|t| (t, w, h));
            }
            let Some((staging, _, _)) = self.staging.as_ref() else {
                return Err("leer de la GPU: sin textura".to_string());
            };
            self.context.CopySubresourceRegion(staging, 0, 0, 0, 0, &texture, index, None);
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut map)).map_err(fail)?;
            let (stride, rows) = (map.RowPitch as usize, h as usize);
            // SAFETY: una textura NV12 mapeada tiene `rows` filas de Y y la mitad de UV, de `RowPitch` bytes
            let data = std::slice::from_raw_parts(map.pData as *const u8, stride * (rows + rows / 2));
            let res = nv12_to_yuv(data, stride, rows, visible, out);
            self.context.Unmap(staging, 0);
            res
        }
    }

    /// Copia el área visible de un NV12 de `rows` filas de Y a planos sueltos.
    pub(super) fn nv12_to_yuv(
        data: &[u8],
        stride: usize,
        rows: usize,
        (w, h): (usize, usize),
        out: &mut YuvFrame,
    ) -> Result<(), String> {
        if w < 2 || h < 2 || w > stride || h > rows || data.len() < stride * (rows + rows / 2) {
            return Err(format!("cuadro NV12 incompleto ({w}x{h}, {} bytes)", data.len()));
        }
        let (uv_w, uv_h) = (w / 2, h / 2);
        out.width = w;
        out.height = h;
        out.y_stride = w;
        out.uv_stride = uv_w;
        out.y.resize(w * h, 0);
        out.u.resize(uv_w * uv_h, 128);
        out.v.resize(uv_w * uv_h, 128);
        for (dst, src) in out.y.chunks_exact_mut(w).zip(data.chunks_exact(stride)) {
            dst.copy_from_slice(&src[..w]);
        }
        // El plano UV empieza después del alto decodificado, no del visible
        let uv = data[stride * rows..].chunks_exact(stride);
        for ((us, vs), src) in out.u.chunks_exact_mut(uv_w).zip(out.v.chunks_exact_mut(uv_w)).zip(uv) {
            for ((u, v), px) in us.iter_mut().zip(vs).zip(src.chunks_exact(2)) {
                *u = px[0];
                *v = px[1];
            }
        }
        Ok(())
    }

    pub struct MfVideoDecoder {
        codec: MfCodec,
        gpu: Option<Gpu>,
        /// Paquetes que entraron desde el último cuadro.
        waiting: u32,
        #[cfg(test)]
        pub(super) break_gpu: bool,
        #[cfg(test)]
        fail_next: bool,
        mft: IMFTransform,
        width: usize,
        height: usize,
        /// Área visible: el cuadro decodificado viene rellenado a múltiplos de 16 (1080 -> 1088).
        visible: (usize, usize),
        color: YuvColor,
        stride: usize,
        pts_100ns: i64,
        out_buf_size: u32,
        provides_samples: bool,
        /// Memoria para el próximo cuadro cuando el decodificador no trae la suya: pedirla de nuevo son 3 MB por vuelta.
        spare_output: Option<IMFSample>,
    }

    impl MfVideoDecoder {
        /// Decodifica en la GPU si se puede; si no, por procesador.
        pub fn new(codec: MfCodec) -> Result<Self, String> {
            Self::open(codec, true).or_else(|_| Self::open(codec, false))
        }

        /// El próximo paquete falla, como si llegara roto.
        #[cfg(test)]
        pub fn fail_next(&mut self) {
            self.fail_next = true;
        }

        pub fn on_gpu(&self) -> bool {
            self.gpu.is_some()
        }

        pub(crate) fn open(codec: MfCodec, use_gpu: bool) -> Result<Self, String> {
            load_mfplat()?;
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                MFStartup(MF_VERSION, MFSTARTUP_LITE)
                    .map_err(|e| format!("MFStartup: {e}"))?;

                let mft: IMFTransform = match codec {
                    MfCodec::H264 => CoCreateInstance(
                        &CLSID_MS_H264_DECODER,
                        None,
                        CLSCTX_INPROC_SERVER,
                    )
                    .map_err(|e| format!("CoCreateInstance H264 MFT: {e}"))?,
                    MfCodec::Hevc => Self::create_hevc_mft()?,
                };

                // Activar baja latencia si el MFT soporta atributos
                if let Ok(attrs) = mft.GetAttributes() {
                    let _ = attrs.SetUINT32(&MF_LOW_LATENCY_GUID, 1);
                }

                // La placa se ofrece antes de negociar los formatos
                let gpu = if use_gpu {
                    let aware = mft
                        .GetAttributes()
                        .and_then(|a| a.GetUINT32(&MF_SA_D3D11_AWARE))
                        .unwrap_or(0);
                    if aware == 0 {
                        return Err("el decodificador no usa Direct3D 11".to_string());
                    }
                    let gpu = Gpu::new().map_err(|e| format!("Direct3D 11: {e}"))?;
                    mft.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, gpu.manager.as_raw() as usize)
                        .map_err(|e| format!("SET_D3D_MANAGER: {e}"))?;
                    Some(gpu)
                } else {
                    None
                };

                // Tipo de entrada
                let in_type: IMFMediaType = MFCreateMediaType()
                    .map_err(|e| format!("MFCreateMediaType in: {e}"))?;
                in_type
                    .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
                    .map_err(|e| format!("SetGUID major: {e}"))?;
                let subtype = match codec {
                    MfCodec::H264 => MFVideoFormat_H264,
                    MfCodec::Hevc => MFVideoFormat_HEVC,
                };
                in_type
                    .SetGUID(&MF_MT_SUBTYPE, &subtype)
                    .map_err(|e| format!("SetGUID subtype: {e}"))?;
                if codec == MfCodec::Hevc {
                    // El de H.265 no ofrece salida sin un tamaño. Es provisorio, y a propósito uno que ninguna
                    // cámara manda: el primer cuadro avisa el cambio y ahí se leen el tamaño y el color reales.
                    in_type
                        .SetUINT64(&MF_MT_FRAME_SIZE, 256 << 32 | 144)
                        .map_err(|e| format!("SetUINT64 tamaño: {e}"))?;
                }
                mft.SetInputType(0, &in_type, 0)
                    .map_err(|e| format!("SetInputType: {e}"))?;

                let mut dec = Self {
                    codec,
                    gpu,
                    waiting: 0,
                    #[cfg(test)]
                    break_gpu: false,
                    #[cfg(test)]
                    fail_next: false,
                    mft,
                    width: 0,
                    height: 0,
                    visible: (0, 0),
                    color: YuvColor::default(),
                    stride: 0,
                    pts_100ns: 0,
                    out_buf_size: 0,
                    provides_samples: false,
                    spare_output: None,
                };
                dec.configure_nv12_output()?;

                let _ = dec.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
                let _ = dec.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);
                Ok(dec)
            }
        }

        unsafe fn create_hevc_mft() -> Result<IMFTransform, String> {
            let input_info = MFT_REGISTER_TYPE_INFO {
                guidMajorType: MFMediaType_Video,
                guidSubtype: MFVideoFormat_HEVC,
            };
            let mut activates_ptr: *mut Option<IMFActivate> = ptr::null_mut();
            let mut count: u32 = 0;
            MFTEnumEx(
                MFT_CATEGORY_VIDEO_DECODER,
                // Sin MFT_ENUM_FLAG_HARDWARE: esos son asincrónicos y piden otro manejo. El de Microsoft
                // es sincrónico y usa la placa igual.
                MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER,
                Some(&input_info),
                None,
                &mut activates_ptr,
                &mut count,
            )
            .map_err(|e| format!("MFTEnumEx HEVC: {e}"))?;

            if count == 0 || activates_ptr.is_null() {
                return Err("No hay decodificador HEVC (H.265) disponible en Windows".to_string());
            }
            let slice = std::slice::from_raw_parts(activates_ptr, count as usize);
            let mut result: Result<IMFTransform, String> =
                Err("No se pudo activar el decodificador HEVC".to_string());
            for act in slice.iter().flatten() {
                if let Ok(t) = act.ActivateObject::<IMFTransform>() {
                    result = Ok(t);
                    break;
                }
            }
            // Liberar referencias del array devuelto por MFTEnumEx
            for i in 0..count as usize {
                ptr::drop_in_place(activates_ptr.add(i));
            }
            CoTaskMemFree(Some(activates_ptr as *const _));
            result
        }

        unsafe fn configure_nv12_output(&mut self) -> Result<(), String> {
            let mut idx = 0u32;
            let mut chosen: Option<IMFMediaType> = None;
            while let Ok(mt) = self.mft.GetOutputAvailableType(0, idx) {
                if let Ok(sub) = mt.GetGUID(&MF_MT_SUBTYPE) {
                    if sub == MFVideoFormat_NV12 {
                        chosen = Some(mt);
                        break;
                    }
                }
                idx += 1;
            }
            let out_type = chosen.ok_or_else(|| "El MFT no ofrece salida NV12".to_string())?;
            self.mft
                .SetOutputType(0, &out_type, 0)
                .map_err(|e| format!("SetOutputType NV12: {e}"))?;

            if let Ok(cur) = self.mft.GetOutputCurrentType(0) {
                if let Ok(packed) = cur.GetUINT64(&MF_MT_FRAME_SIZE) {
                    self.width = (packed >> 32) as usize;
                    self.height = (packed & 0xFFFF_FFFF) as usize;
                }
                if let Ok(s) = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE) {
                    self.stride = (s as i32).unsigned_abs() as usize;
                } else {
                    self.stride = self.width;
                }
                // Lo que dice el propio video; si no lo dice, alta definición es BT.709, como en cualquier reproductor
                let matrix = cur.GetUINT32(&MF_MT_YUV_MATRIX).unwrap_or(0) as i32;
                self.color = YuvColor {
                    bt709: matrix == MFVideoTransferMatrix_BT709.0
                        || (matrix != MFVideoTransferMatrix_BT601.0
                            && matrix != MFVideoTransferMatrix_SMPTE240M.0
                            && self.width.min(self.height) >= 720),
                    full_range: cur.GetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE).unwrap_or(0) as i32 == MFNominalRange_0_255.0,
                };
                // MFVideoArea: dos MFOffset (4 bytes cada uno) y después ancho y alto en i32
                let mut area = [0u8; 16];
                self.visible = (self.width, self.height);
                if cur.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, &mut area, None).is_ok() {
                    let side = |at: usize| usize::try_from(i32::from_le_bytes([area[at], area[at + 1], area[at + 2], area[at + 3]])).unwrap_or(0);
                    let (w, h) = (side(8), side(12));
                    if (1..=self.width).contains(&w) && (1..=self.height).contains(&h) {
                        self.visible = (w, h);
                    }
                }
            }

            let info: MFT_OUTPUT_STREAM_INFO = self
                .mft
                .GetOutputStreamInfo(0)
                .map_err(|e| format!("GetOutputStreamInfo: {e}"))?;
            self.out_buf_size = info.cbSize;
            // MFT_OUTPUT_STREAM_PROVIDES_SAMPLES = 0x100, MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES = 0x200
            self.provides_samples = (info.dwFlags & 0x300) != 0;
            self.spare_output = None;
            Ok(())
        }

        /// `true` si `out` tiene un cuadro nuevo. Si la GPU falla o no entrega nada, pasa a decodificar
        /// por procesador (ver `on_gpu`) y la imagen vuelve con el próximo cuadro clave.
        pub fn decode(&mut self, nal: &[u8], out: &mut YuvFrame) -> Result<bool, String> {
            #[cfg(test)]
            if std::mem::take(&mut self.fail_next) {
                return Err("falla simulada".to_string());
            }
            let res = self.decode_once(nal, out);
            self.waiting = if matches!(res, Ok(true)) { 0 } else { self.waiting + 1 };
            if self.gpu.is_none() || (res.is_ok() && self.waiting < GPU_PATIENCE) {
                return res;
            }
            *self = Self::open(self.codec, false)?;
            self.decode_once(nal, out)
        }

        fn decode_once(&mut self, nal: &[u8], out: &mut YuvFrame) -> Result<bool, String> {
            unsafe {
                let sample: IMFSample = MFCreateSample()
                    .map_err(|e| format!("MFCreateSample: {e}"))?;
                let buf: IMFMediaBuffer = MFCreateMemoryBuffer(nal.len() as u32)
                    .map_err(|e| format!("MFCreateMemoryBuffer: {e}"))?;
                let mut dst_ptr: *mut u8 = ptr::null_mut();
                buf.Lock(&mut dst_ptr, None, None)
                    .map_err(|e| format!("Buffer Lock: {e}"))?;
                ptr::copy_nonoverlapping(nal.as_ptr(), dst_ptr, nal.len());
                buf.Unlock().map_err(|e| format!("Buffer Unlock: {e}"))?;
                buf.SetCurrentLength(nal.len() as u32)
                    .map_err(|e| format!("SetCurrentLength: {e}"))?;
                sample
                    .AddBuffer(&buf)
                    .map_err(|e| format!("AddBuffer: {e}"))?;
                let _ = sample.SetSampleTime(self.pts_100ns);
                let _ = sample.SetSampleDuration(333_333);
                self.pts_100ns = self.pts_100ns.wrapping_add(333_333);

                let mut got_frame = false;
                if let Err(e) = self.mft.ProcessInput(0, &sample, 0) {
                    // Si el MFT no acepta más entrada, drenar primero e intentar de nuevo
                    got_frame = self.drain_one(out)?;
                    self.mft
                        .ProcessInput(0, &sample, 0)
                        .map_err(|_| format!("ProcessInput: {e}"))?;
                }
                for _ in 0..4 {
                    if !self.drain_one(out)? {
                        break;
                    }
                    got_frame = true;
                }
                Ok(got_frame)
            }
        }

        /// `false` si hace falta más entrada. Un cambio de formato no trae imagen: se vuelve a pedir.
        unsafe fn drain_one(&mut self, out: &mut YuvFrame) -> Result<bool, String> {
            for _ in 0..4 {
                let own = if self.provides_samples {
                    None
                } else {
                    Some(match self.spare_output.take() {
                        Some(sample) => sample,
                        None => self.output_sample()?,
                    })
                };
                let mut out_data = [MFT_OUTPUT_DATA_BUFFER {
                    dwStreamID: 0,
                    pSample: std::mem::ManuallyDrop::new(own),
                    dwStatus: 0,
                    pEvents: std::mem::ManuallyDrop::new(None),
                }];
                let mut status = 0u32;
                let res = self.mft.ProcessOutput(0, &mut out_data, &mut status);

                // Recuperar ownership del sample y eventos para evitar leaks
                let returned_sample = std::mem::ManuallyDrop::into_inner(ptr::read(&out_data[0].pSample));
                let _returned_events = std::mem::ManuallyDrop::into_inner(ptr::read(&out_data[0].pEvents));

                match res {
                    Ok(()) => {
                        let Some(sample) = returned_sample else { return Ok(false) };
                        self.copy_frame(&sample, out)?;
                        self.keep_output(sample);
                        return Ok(true);
                    }
                    Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => self.configure_nv12_output()?,
                    Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => {
                        if let Some(sample) = returned_sample {
                            self.keep_output(sample);
                        }
                        return Ok(false);
                    }
                    Err(e) => return Err(format!("ProcessOutput: {e}")),
                }
            }
            Ok(false)
        }

        /// Guarda la memoria para el próximo cuadro, vacía. Si es del decodificador, se devuelve.
        unsafe fn keep_output(&mut self, sample: IMFSample) {
            let emptied = !self.provides_samples
                && sample.GetBufferByIndex(0).and_then(|b| b.SetCurrentLength(0)).is_ok();
            self.spare_output = emptied.then_some(sample);
        }

        unsafe fn output_sample(&self) -> Result<IMFSample, String> {
            let s = MFCreateSample().map_err(|e| format!("MFCreateSample out: {e}"))?;
            let min_sz = self.out_buf_size.max((self.width * self.height * 3 / 2) as u32).max(65536);
            let b = MFCreateMemoryBuffer(min_sz).map_err(|e| format!("MFCreateMemoryBuffer out: {e}"))?;
            s.AddBuffer(&b).map_err(|e| format!("AddBuffer out: {e}"))?;
            Ok(s)
        }

        unsafe fn copy_frame(&mut self, sample: &IMFSample, out: &mut YuvFrame) -> Result<(), String> {
            out.color = self.color;
            if let Some(gpu) = self.gpu.as_mut() {
                #[cfg(test)]
                if self.break_gpu {
                    return Err("falla simulada de la GPU".to_string());
                }
                // Con la placa puesta el MFT igual puede entregar memoria común (perfil no soportado)
                if let Ok(buf) = sample.GetBufferByIndex(0).and_then(|b| b.cast::<IMFDXGIBuffer>()) {
                    return gpu.read(&buf, self.visible, out);
                }
            }
            let buf = sample
                .ConvertToContiguousBuffer()
                .map_err(|e| format!("ConvertToContiguousBuffer: {e}"))?;
            let mut src_ptr: *mut u8 = ptr::null_mut();
            let mut cur_len = 0u32;
            buf.Lock(&mut src_ptr, None, Some(&mut cur_len))
                .map_err(|e| format!("Lock out: {e}"))?;
            let data = std::slice::from_raw_parts(src_ptr, cur_len as usize);
            let res = nv12_to_yuv(data, self.stride.max(self.width), self.height, self.visible, out);
            let _ = buf.Unlock();
            res
        }
    }

    impl Drop for MfVideoDecoder {
        fn drop(&mut self) {
            unsafe {
                let _ = self.mft.ProcessMessage(MFT_MESSAGE_COMMAND_FLUSH, 0);
            }
        }
    }
}

#[cfg(windows)]
pub use imp::{MfCodec, MfVideoDecoder};

#[cfg(not(windows))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MfCodec {
    H264,
    Hevc,
}

#[cfg(not(windows))]
pub struct MfVideoDecoder;

#[cfg(not(windows))]
impl MfVideoDecoder {
    pub fn new(_codec: MfCodec) -> Result<Self, String> {
        Err("Media Foundation solo está disponible en Windows".to_string())
    }
    pub fn decode(&mut self, _nal: &[u8], _out: &mut crate::video::YuvFrame) -> Result<bool, String> {
        Ok(false)
    }
    pub fn on_gpu(&self) -> bool {
        false
    }
}

#[cfg(all(test, windows))]
pub(crate) mod tests {
    use super::*;
    use crate::video::YuvFrame;

    /// Separa un flujo Annex B en cuadros por el delimitador de acceso (NAL 9).
    fn access_units(stream: &[u8]) -> Vec<&[u8]> {
        access_units_of(stream, false)
    }

    fn access_units_of(stream: &[u8], hevc: bool) -> Vec<&[u8]> {
        // Delimitador: tipo 9 en H.264, 35 en H.265
        let is_aud = |b: u8| if hevc { b >> 1 & 0x3F == 35 } else { b & 0x1F == 9 };
        let mut starts: Vec<usize> = stream
            .windows(5)
            .enumerate()
            .filter(|(_, w)| w[..4] == [0, 0, 0, 1] && is_aud(w[4]))
            .map(|(i, _)| i)
            .collect();
        starts.push(stream.len());
        starts.windows(2).map(|p| &stream[p[0]..p[1]]).collect()
    }

    /// Sin decodificador propio de respaldo, H.264 depende de este camino. 320x180 no es múltiplo
    /// de 16: también comprueba que no se cuelen las filas de relleno.
    #[test]
    fn decodifica_h264_con_media_foundation() {
        let stream = include_bytes!("../testdata/rojo_320x180.h264");
        let mut dec = MfVideoDecoder::new(MfCodec::H264).expect("sin decodificador H.264 de Windows");
        let mut frame = YuvFrame::default();
        let mut frames = 0;
        for unit in access_units(stream) {
            if dec.decode(unit, &mut frame).expect("no decodificó") && frame.width > 0 {
                frames += 1;
            }
        }
        assert!(frames > 0, "no salió ningún cuadro");
        assert_eq!((frame.width, frame.height), (320, 180));
        let mid = 90 * frame.y_stride + 160;
        let uv_mid = 45 * frame.uv_stride + 80;
        assert!((70..=95).contains(&frame.y[mid]), "Y={}", frame.y[mid]);
        assert!(frame.u[uv_mid] < 110 && frame.v[uv_mid] > 220, "U={} V={}", frame.u[uv_mid], frame.v[uv_mid]);
    }

    /// H.265 viene de una extensión de la Store que puede no estar: sin ella la app usa H.264.
    #[test]
    fn decodifica_h265_por_gpu_y_por_procesador() {
        let stream = include_bytes!("../testdata/rojo_320x180.hevc");
        for gpu in [false, true] {
            let mut dec = match MfVideoDecoder::open(MfCodec::Hevc, gpu) {
                Ok(dec) => dec,
                Err(e) if e.contains("No hay decodificador HEVC") || e.contains("Direct3D 11") => {
                    eprintln!("prueba salteada (gpu={gpu}): {e}");
                    continue;
                }
                Err(e) => panic!("gpu={gpu}: {e}"),
            };
            let mut frame = YuvFrame::default();
            let mut frames = 0;
            for unit in access_units_of(stream, true) {
                frames += usize::from(dec.decode(unit, &mut frame).expect("no decodificó"));
            }
            assert!(frames > 0, "no salió ningún cuadro (gpu={gpu})");
            assert_eq!(dec.on_gpu(), gpu, "se cayó a procesador");
            assert_eq!((frame.width, frame.height), (320, 180));
            let (mid, uv_mid) = (90 * frame.y_stride + 160, 45 * frame.uv_stride + 80);
            assert!((70..=95).contains(&frame.y[mid]), "Y={}", frame.y[mid]);
            assert!(frame.u[uv_mid] < 110 && frame.v[uv_mid] > 220, "U={} V={}", frame.u[uv_mid], frame.v[uv_mid]);
        }
    }

    /// Tiempo de CPU del proceso, en milisegundos.
    pub(crate) fn cpu_ms() -> f64 {
        use windows_sys::Win32::Foundation::FILETIME;
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
        let mut t = [FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 }; 4];
        let [a, b, k, u] = &mut t;
        unsafe { GetProcessTimes(GetCurrentProcess(), a, b, k, u) };
        let ms = |f: &FILETIME| (u64::from(f.dwHighDateTime) << 32 | u64::from(f.dwLowDateTime)) as f64 / 1e4;
        ms(k) + ms(u)
    }

    /// Medición a mano, a 30 cuadros por segundo reales:
    /// `MR_BENCH=video.h264 cargo test --release -- --ignored mide_decodificacion --nocapture`
    #[test]
    #[ignore]
    fn mide_decodificacion() {
        use std::time::{Duration, Instant};
        for path in std::env::var("MR_BENCH").expect("falta MR_BENCH").split(',') {
            let stream = std::fs::read(path).unwrap();
            let hevc = path.ends_with("hevc");
            let units = access_units_of(&stream, hevc);
            for mode in MODES {
                let mut dec = open(if hevc { MfCodec::Hevc } else { MfCodec::H264 }, mode);
                let mut out = YuvFrame::default();
                let (mut ms, mut frames) = (Vec::new(), 0);
                let (t0, c0) = (Instant::now(), cpu_ms());
                for (i, unit) in units.iter().enumerate() {
                    let due = Duration::from_micros(33_333) * i as u32;
                    std::thread::sleep(due.saturating_sub(t0.elapsed()));
                    let t = Instant::now();
                    frames += usize::from(dec.decode(unit, &mut out).unwrap());
                    ms.push(t.elapsed().as_secs_f64() * 1e3);
                }
                let (wall, cpu) = (t0.elapsed().as_secs_f64() * 1e3, cpu_ms() - c0);
                ms.sort_by(f64::total_cmp);
                eprintln!(
                    "{path} {mode}: {}x{} {frames}/{} cuadros, mediana {:.2} ms, p95 {:.2} ms, CPU {:.2} ms/cuadro ({:.0} % de un núcleo)",
                    out.width, out.height, units.len(), ms[ms.len() / 2], ms[ms.len() * 95 / 100],
                    cpu / units.len() as f64, cpu / wall * 100.0
                );
            }
        }
    }
    /// Un formato que cambia a mitad de camino no puede devolver el cuadro anterior como si fuera nuevo.
    #[test]
    fn un_cambio_de_formato_no_repite_el_cuadro_viejo() {
        let stream = include_bytes!("../testdata/rojo_320x180.h264");
        let mut dec = MfVideoDecoder::open(MfCodec::H264, false).unwrap();
        // Marca: un cuadro reciclado de otra sesión, con otro tamaño
        let mut out = YuvFrame { width: 9999, height: 9999, ..Default::default() };
        for unit in access_units(stream) {
            if dec.decode(unit, &mut out).unwrap() {
                assert_eq!((out.width, out.height), (320, 180), "se dio por nuevo un cuadro reciclado");
            }
        }
        assert_eq!(out.width, 320);
    }

    fn decode_all(dec: &mut MfVideoDecoder, stream: &[u8]) -> Vec<(Vec<u8>, Vec<u8>, Vec<u8>)> {
        let mut all = Vec::new();
        for unit in access_units(stream) {
            let mut f = YuvFrame::default();
            if dec.decode(unit, &mut f).unwrap() {
                all.push((f.y, f.u, f.v));
            }
        }
        all
    }

    /// H.264 es exacto: la placa y el procesador tienen que dar los mismos píxeles.
    #[test]
    fn la_gpu_da_lo_mismo_que_el_procesador() {
        let stream = include_bytes!("../testdata/rojo_320x180.h264");
        let Ok(mut gpu) = MfVideoDecoder::open(MfCodec::H264, true) else {
            eprintln!("sin decodificación por GPU en esta PC: prueba salteada");
            return;
        };
        let got = decode_all(&mut gpu, stream);
        let want = decode_all(&mut MfVideoDecoder::open(MfCodec::H264, false).unwrap(), stream);
        assert!(!want.is_empty());
        // Los dos trabajan en paralelo: con la PC ocupada un cuadro sale un paso después, y puede tapar a otro o no
        // llegar antes del final. Cambia cuántos se ven, nunca su contenido ni su orden.
        assert!(got.len().abs_diff(want.len()) <= 2, "{} y {}", got.len(), want.len());
        let (short, long) = if got.len() < want.len() { (&got, &want) } else { (&want, &got) };
        let mut rest = long.iter();
        assert!(short.iter().all(|frame| rest.any(|other| other == frame)), "la imagen de la GPU no coincide");
        assert!(gpu.on_gpu(), "se pasó al procesador: no se comparó nada");
    }

    /// El color viaja marcado en el video: sin respetarlo, los rojos salen naranjas.
    #[test]
    fn la_matriz_y_el_rango_salen_del_video() {
        use crate::scaler::{Framing, Scaler, YuvColor};
        for (stream, bt709, full_range) in [
            (&include_bytes!("../testdata/rojo_709.h264")[..], true, false),
            (&include_bytes!("../testdata/rojo_601.h264")[..], false, false),
            (&include_bytes!("../testdata/rojo_709_completo.h264")[..], true, true),
        ] {
            for mode in MODES {
                let mut dec = match MfVideoDecoder::open(MfCodec::H264, mode == "gpu") {
                    Err(_) if mode == "gpu" => continue,
                    dec => dec.unwrap(),
                };
                let mut out = YuvFrame::default();
                let got = access_units(stream).iter().filter(|u| dec.decode(u, &mut out).unwrap()).count();
                assert!(got > 0);
                assert_eq!(dec.on_gpu(), mode == "gpu");
                assert_eq!(out.color, YuvColor { bt709, full_range }, "{mode}");
                let mut canvas = Vec::new();
                Scaler::default().yuv(&out, &Framing::fit((320, 180)), &mut canvas);
                assert!(canvas[0] > 245 && canvas[1] < 12 && canvas[2] < 12, "{mode}: {:?}", &canvas[..3]);
            }
        }
    }

    #[test]
    fn si_la_gpu_falla_sigue_por_procesador() {
        let stream = include_bytes!("../testdata/rojo_320x180.h264");
        let Ok(mut dec) = MfVideoDecoder::open(MfCodec::H264, true) else {
            eprintln!("sin decodificación por GPU en esta PC: prueba salteada");
            return;
        };
        assert!(dec.on_gpu());
        dec.break_gpu = true;
        let got = decode_all(&mut dec, stream);
        assert!(!dec.on_gpu());
        assert!(!got.is_empty(), "no volvió la imagen");
    }

    #[test]
    fn nv12_incompleto_no_se_publica() {
        let mut out = YuvFrame::default();
        assert!(super::imp::nv12_to_yuv(&[0; 100], 16, 16, (16, 16), &mut out).is_err());
        assert_eq!(out.width, 0);
    }

    const MODES: [&str; 2] = ["procesador", "gpu"];
    fn open(codec: MfCodec, mode: &str) -> MfVideoDecoder {
        MfVideoDecoder::open(codec, mode == "gpu").unwrap()
    }
}
