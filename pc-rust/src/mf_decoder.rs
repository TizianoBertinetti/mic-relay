//! Decodificador de video H.264 / H.265 (HEVC) vía Windows Media Foundation.
//!
//! Usa el MFT nativo de Windows (`CLSID_CMSH264DecoderMFT` para H.264 y `MFTEnumEx` para HEVC)
//! con salida NV12 convertida directamente a `YuvFrame` (I420). Es el único decodificador
//! de H.264 / H.265 de la app: no se distribuye ningún códec propio (patentes). Si Windows no lo
//! tiene (ediciones N sin Media Feature Pack), la cámara solo funciona en JPEG.
//! `mfplat.dll` se enlaza con carga diferida (`build.rs`): no llamar a nada suyo antes de `new`.

#[cfg(windows)]
mod imp {
    use std::ptr;

    use windows::core::GUID;
    use windows::Win32::Media::MediaFoundation::{
        IMFActivate, IMFMediaBuffer, IMFMediaType, IMFSample, IMFTransform,
        MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample, MFStartup, MFTEnumEx,
        MFMediaType_Video, MFVideoFormat_H264, MFVideoFormat_HEVC, MFVideoFormat_NV12,
        MFT_CATEGORY_VIDEO_DECODER, MFT_ENUM_FLAG_HARDWARE, MFT_ENUM_FLAG_SORTANDFILTER,
        MFT_ENUM_FLAG_SYNCMFT, MFT_MESSAGE_COMMAND_FLUSH, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
        MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_OUTPUT_DATA_BUFFER, MFT_OUTPUT_STREAM_INFO,
        MFT_REGISTER_TYPE_INFO, MF_E_TRANSFORM_NEED_MORE_INPUT, MF_E_TRANSFORM_STREAM_CHANGE,
        MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_MINIMUM_DISPLAY_APERTURE,
        MF_MT_SUBTYPE, MF_VERSION, MFSTARTUP_LITE,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
    };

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

    pub struct MfVideoDecoder {
        mft: IMFTransform,
        width: usize,
        height: usize,
        /// Área visible: el cuadro decodificado viene rellenado a múltiplos de 16 (1080 -> 1088).
        visible: (usize, usize),
        stride: usize,
        pts_100ns: i64,
        out_buf_size: u32,
        provides_samples: bool,
    }

    impl MfVideoDecoder {
        pub fn new(codec: MfCodec) -> Result<Self, String> {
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
                mft.SetInputType(0, &in_type, 0)
                    .map_err(|e| format!("SetInputType: {e}"))?;

                let mut dec = Self {
                    mft,
                    width: 0,
                    height: 0,
                    visible: (0, 0),
                    stride: 0,
                    pts_100ns: 0,
                    out_buf_size: 0,
                    provides_samples: false,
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
                MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER,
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
            Ok(())
        }

        pub fn decode(&mut self, nal: &[u8], out: &mut YuvFrame) -> Result<bool, String> {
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

                if let Err(e) = self.mft.ProcessInput(0, &sample, 0) {
                    // Si el MFT no acepta más entrada, drenar primero e intentar de nuevo
                    let _ = self.drain_one(out);
                    self.mft
                        .ProcessInput(0, &sample, 0)
                        .map_err(|_| format!("ProcessInput: {e}"))?;
                }

                let mut got_frame = false;
                for _ in 0..4 {
                    match self.drain_one(out)? {
                        true => got_frame = true,
                        false => break,
                    }
                }
                Ok(got_frame)
            }
        }

        unsafe fn drain_one(&mut self, out: &mut YuvFrame) -> Result<bool, String> {
            let mut out_sample: Option<IMFSample> = if self.provides_samples {
                None
            } else {
                let s = MFCreateSample().map_err(|e| format!("MFCreateSample out: {e}"))?;
                let min_sz = self.out_buf_size.max((self.width * self.height * 3 / 2) as u32).max(65536);
                let b = MFCreateMemoryBuffer(min_sz)
                    .map_err(|e| format!("MFCreateMemoryBuffer out: {e}"))?;
                s.AddBuffer(&b).map_err(|e| format!("AddBuffer out: {e}"))?;
                Some(s)
            };

            let mut out_data = [MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: 0,
                pSample: std::mem::ManuallyDrop::new(out_sample.take()),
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
                    if let Some(sample) = returned_sample {
                        self.copy_nv12_to_yuv(&sample, out)?;
                        return Ok(true);
                    }
                    Ok(false)
                }
                Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    self.configure_nv12_output()?;
                    Ok(true)
                }
                Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => Ok(false),
                Err(e) => Err(format!("ProcessOutput: {e}")),
            }
        }

        unsafe fn copy_nv12_to_yuv(&self, sample: &IMFSample, out: &mut YuvFrame) -> Result<(), String> {
            let buf = sample
                .ConvertToContiguousBuffer()
                .map_err(|e| format!("ConvertToContiguousBuffer: {e}"))?;
            let mut src_ptr: *mut u8 = ptr::null_mut();
            let mut cur_len = 0u32;
            buf.Lock(&mut src_ptr, None, Some(&mut cur_len))
                .map_err(|e| format!("Lock out: {e}"))?;
            let data = std::slice::from_raw_parts(src_ptr, cur_len as usize);

            let (w, h) = self.visible;
            let stride = self.stride.max(self.width);
            let uv_w = w / 2;
            let uv_h = h / 2;

            // El plano UV empieza después del alto decodificado, no del visible
            if w > 0 && h > 0 && data.len() >= stride * (self.height + self.height / 2) {
                out.width = w;
                out.height = h;
                out.y_stride = w;
                out.uv_stride = uv_w;
                out.y.resize(w * h, 0);
                out.u.resize(uv_w * uv_h, 128);
                out.v.resize(uv_w * uv_h, 128);

                for row in 0..h {
                    let s_off = row * stride;
                    let d_off = row * w;
                    out.y[d_off..d_off + w].copy_from_slice(&data[s_off..s_off + w]);
                }

                let uv_base = stride * self.height;
                for row in 0..uv_h {
                    let s_row = &data[uv_base + row * stride..uv_base + row * stride + uv_w * 2];
                    let u_dst = &mut out.u[row * uv_w..row * uv_w + uv_w];
                    let v_dst = &mut out.v[row * uv_w..row * uv_w + uv_w];
                    for i in 0..uv_w {
                        u_dst[i] = s_row[i * 2];
                        v_dst[i] = s_row[i * 2 + 1];
                    }
                }
            }

            let _ = buf.Unlock();
            Ok(())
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
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use crate::video::YuvFrame;

    /// Separa un flujo Annex B en cuadros por el delimitador de acceso (NAL 9).
    fn access_units(stream: &[u8]) -> Vec<&[u8]> {
        let mut starts: Vec<usize> = stream
            .windows(5)
            .enumerate()
            .filter(|(_, w)| w[..4] == [0, 0, 0, 1] && w[4] & 0x1F == 9)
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
}
