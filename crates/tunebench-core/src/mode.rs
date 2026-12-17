#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Audio,
    Video { height: Option<u32> },
}

impl Mode {
    pub fn for_setting(video: bool, area_height: Option<u32>) -> Mode {
        if video {
            Mode::Video {
                height: area_height,
            }
        } else {
            Mode::Audio
        }
    }

    pub fn is_video(self) -> bool {
        matches!(self, Mode::Video { .. })
    }

    pub fn same_kind(self, other: Mode) -> bool {
        self.is_video() == other.is_video()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VariantHeight {
    pub index: u32,
    pub height: Option<u32>,
}

pub fn pick_variant(variants: &[VariantHeight], want_height: Option<u32>) -> Option<u32> {
    let known: Vec<(u32, u32)> = variants
        .iter()
        .filter_map(|v| Some((v.index, v.height?)))
        .collect();
    let largest = known.iter().max_by_key(|(_, h)| *h).map(|(i, _)| *i);
    let Some(want) = want_height else {
        return largest;
    };
    known
        .iter()
        .filter(|(_, h)| *h >= want)
        .min_by_key(|(_, h)| *h)
        .map(|(i, _)| *i)
        .or(largest)
}

pub fn video_area_height(area_px: (f32, f32)) -> Option<u32> {
    let h = area_px.1;
    (h.is_finite() && h >= 1.0).then(|| h.round() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ladder() -> Vec<VariantHeight> {
        [144, 240, 360, 480, 720, 1080]
            .iter()
            .enumerate()
            .map(|(i, h)| VariantHeight {
                index: i as u32,
                height: Some(*h),
            })
            .collect()
    }

    #[test]
    fn the_smallest_variant_at_least_as_tall_as_the_area_is_chosen() {
        assert_eq!(pick_variant(&ladder(), Some(450)), Some(3));
        assert_eq!(pick_variant(&ladder(), Some(720)), Some(4));
        assert_eq!(pick_variant(&ladder(), Some(1)), Some(0));
    }

    #[test]
    fn an_area_taller_than_every_variant_takes_the_tallest() {
        assert_eq!(pick_variant(&ladder(), Some(4000)), Some(5));
    }

    #[test]
    fn no_known_area_takes_the_tallest_and_no_heights_take_nothing() {
        assert_eq!(pick_variant(&ladder(), None), Some(5));
        let blind = [VariantHeight {
            index: 0,
            height: None,
        }];
        assert_eq!(pick_variant(&blind, Some(300)), None);
        assert_eq!(pick_variant(&[], None), None);
    }

    #[test]
    fn the_pick_follows_the_area_for_every_height_in_the_ladder() {
        for want in 1..2200u32 {
            let i = pick_variant(&ladder(), Some(want)).unwrap();
            let h = ladder()[i as usize].height.unwrap();
            assert!(h >= want || i == 5, "{want} -> {h}");
            if i > 0 {
                assert!(
                    ladder()[i as usize - 1].height.unwrap() < want,
                    "{want} -> {h}"
                );
            }
        }
    }

    #[test]
    fn the_area_height_is_the_rounded_pixel_height_or_unknown() {
        assert_eq!(video_area_height((800.0, 449.6)), Some(450));
        assert_eq!(video_area_height((0.0, 0.0)), None);
        assert_eq!(video_area_height((f32::NAN, f32::NAN)), None);
    }

    #[test]
    fn a_setting_makes_a_mode() {
        assert_eq!(Mode::for_setting(false, Some(300)), Mode::Audio);
        assert_eq!(
            Mode::for_setting(true, Some(300)),
            Mode::Video { height: Some(300) }
        );
        assert!(Mode::Video { height: None }.same_kind(Mode::Video { height: Some(9) }));
        assert!(!Mode::Audio.same_kind(Mode::Video { height: None }));
    }
}
