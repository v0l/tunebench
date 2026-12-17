use lumina_video_core::video::{CpuFrame, PixelFormat, Plane};
use tunebench_ui::app::Picture;

pub const BT709_FROM_HEIGHT: u32 = 720;

fn clamp(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

fn yuv(y: i32, u: i32, v: i32, bt601: bool) -> [u8; 4] {
    let c = (y - 16) * 298;
    let (d, e) = (u - 128, v - 128);
    let (rv, gu, gv, bu) = if bt601 {
        (409, 100, 208, 516)
    } else {
        (459, 55, 136, 541)
    };
    [
        clamp((c + rv * e + 128) >> 8),
        clamp((c - gu * d - gv * e + 128) >> 8),
        clamp((c + bu * d + 128) >> 8),
        255,
    ]
}

fn row(p: &Plane, y: usize, bytes: usize) -> Option<&[u8]> {
    let start = y.checked_mul(p.stride)?;
    p.data.get(start..start.checked_add(bytes)?)
}

fn sample(row: &[u8], x: usize, wide: Option<u32>) -> i32 {
    match wide {
        None => row[x] as i32,
        Some(shift) => (u16::from_le_bytes([row[x * 2], row[x * 2 + 1]]) >> shift) as i32,
    }
}

pub fn to_rgba(frame: &CpuFrame) -> Option<Picture> {
    let (w, h) = (frame.width as usize, frame.height as usize);
    if w == 0 || h == 0 {
        return None;
    }
    let bt601 = frame.height < BT709_FROM_HEIGHT;
    let mut rgba = vec![0u8; w * h * 4];
    let planes = &frame.planes;
    let (wide, planar, shift) = match frame.format {
        PixelFormat::Yuv420p => (false, true, 0),
        PixelFormat::Yuv420p10 => (true, true, 2),
        PixelFormat::Nv12 => (false, false, 0),
        PixelFormat::P010 => (true, false, 8),
        PixelFormat::Rgb24 | PixelFormat::Rgba | PixelFormat::Bgra => return packed(frame, w, h),
    };
    let width_bytes = if wide { 2 } else { 1 };
    let shift = wide.then_some(shift);
    let cw = w.div_ceil(2);
    for y in 0..h {
        let yr = row(planes.first()?, y, w * width_bytes)?;
        let (ur, vr, ux, vx): (&[u8], &[u8], usize, usize) = if planar {
            (
                row(planes.get(1)?, y / 2, cw * width_bytes)?,
                row(planes.get(2)?, y / 2, cw * width_bytes)?,
                0,
                0,
            )
        } else {
            let uv = row(planes.get(1)?, y / 2, cw * 2 * width_bytes)?;
            (uv, uv, 0, 1)
        };
        for x in 0..w {
            let cx = x / 2;
            let (u, v) = if planar {
                (sample(ur, cx, shift), sample(vr, cx, shift))
            } else {
                (
                    sample(ur, cx * 2 + ux, shift),
                    sample(vr, cx * 2 + vx, shift),
                )
            };
            let px = yuv(sample(yr, x, shift), u, v, bt601);
            rgba[(y * w + x) * 4..(y * w + x) * 4 + 4].copy_from_slice(&px);
        }
    }
    Some(Picture {
        width: frame.width,
        height: frame.height,
        rgba,
    })
}

fn packed(frame: &CpuFrame, w: usize, h: usize) -> Option<Picture> {
    let p = frame.planes.first()?;
    let step = match frame.format {
        PixelFormat::Rgb24 => 3,
        _ => 4,
    };
    let mut rgba = vec![255u8; w * h * 4];
    for y in 0..h {
        let r = row(p, y, w * step)?;
        for x in 0..w {
            let s = &r[x * step..x * step + step];
            let d = &mut rgba[(y * w + x) * 4..(y * w + x) * 4 + 4];
            match frame.format {
                PixelFormat::Bgra => d.copy_from_slice(&[s[2], s[1], s[0], s[3]]),
                PixelFormat::Rgba => d.copy_from_slice(s),
                _ => d[..3].copy_from_slice(s),
            }
        }
    }
    Some(Picture {
        width: frame.width,
        height: frame.height,
        rgba,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plane(w: usize, h: usize, v: u8) -> Plane {
        Plane {
            data: vec![v; w * h],
            stride: w,
        }
    }

    #[test]
    fn limited_range_black_and_white_come_out_as_black_and_white() {
        let f = CpuFrame::new(
            PixelFormat::Yuv420p,
            4,
            4,
            vec![plane(4, 4, 16), plane(2, 2, 128), plane(2, 2, 128)],
        );
        let p = to_rgba(&f).unwrap();
        assert_eq!(&p.rgba[..4], &[0, 0, 0, 255]);
        let f = CpuFrame::new(
            PixelFormat::Yuv420p,
            4,
            4,
            vec![plane(4, 4, 235), plane(2, 2, 128), plane(2, 2, 128)],
        );
        assert_eq!(&to_rgba(&f).unwrap().rgba[..4], &[255, 255, 255, 255]);
    }

    #[test]
    fn nv12_reads_interleaved_chroma_and_respects_stride() {
        let mut uv = vec![0u8; 8 * 2];
        for i in 0..4 {
            uv[i * 2] = 90;
            uv[i * 2 + 1] = 240;
        }
        let y = Plane {
            data: vec![81; 8 * 4],
            stride: 8,
        };
        let f = CpuFrame::new(
            PixelFormat::Nv12,
            4,
            4,
            vec![
                y,
                Plane {
                    data: uv,
                    stride: 8,
                },
            ],
        );
        let p = to_rgba(&f).unwrap();
        assert!(
            p.rgba[0] > 200 && p.rgba[1] < 60 && p.rgba[2] < 60,
            "{:?}",
            &p.rgba[..4]
        );
    }

    #[test]
    fn a_short_plane_is_no_picture_and_not_a_panic() {
        let f = CpuFrame::new(
            PixelFormat::Yuv420p,
            4,
            4,
            vec![plane(4, 2, 16), plane(2, 2, 128), plane(2, 2, 128)],
        );
        assert!(to_rgba(&f).is_none());
    }

    #[test]
    fn packed_bgra_is_swapped_to_rgba() {
        let f = CpuFrame::new(
            PixelFormat::Bgra,
            1,
            1,
            vec![Plane {
                data: vec![1, 2, 3, 4],
                stride: 4,
            }],
        );
        assert_eq!(to_rgba(&f).unwrap().rgba, vec![3, 2, 1, 4]);
    }
}
