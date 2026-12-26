use super::*;

fn sdp(values: &[(&str, u32)]) -> String {
    values
        .iter()
        .map(|(name, value)| format!("a=x-nv-{name}:{value}\r\n"))
        .collect()
}

fn announce(codec: u32, width: u32, height: u32) -> String {
    sdp(&[
        (CODEC, codec),
        ("video[0].clientViewportWd", width),
        ("video[0].clientViewportHt", height),
    ])
}

fn value<'a>(lines: &'a [(String, String)], name: &str) -> Option<&'a str> {
    lines
        .iter()
        .find(|(line, _)| line == name)
        .map(|(_, value)| value.as_str())
}

#[test]
fn av1_limits_move_to_the_av1_scale_for_all_three_controllers() {
    let offer = sdp(&[
        ("vqos[0].drc.upperQpThreshold", 39),
        ("vqos[0].drc.qpMaxResThresholdAdj", 6),
        ("vqos[0].grc.qpMaxResThresholdAdj", 60),
    ]);
    for (width, height, adaptive) in [(3840, 2160, "200"), (2560, 1440, "180")] {
        let lines = av1_quality_limits(&announce(CODEC_AV1, width, height), &offer);
        for (name, expected) in [
            ("drc.upperQpThreshold", "200"),
            ("drc.minAdaptiveQpThreshold", adaptive),
            ("drc.lowerQpThreshold", "100"),
            ("dfc.qpMaxUpperLimit", "200"),
            ("dfc.qpMinUpperLimit", adaptive),
            ("dfc.qpLowerLimit", "100"),
            ("dfc.minQpHeadroom", "20"),
            ("grc.upperQpThreshold", "200"),
            ("grc.qpCodecThresholdAdj", "0"),
            ("drc.qpMaxResThresholdAdj", "30"),
            // One byte: 60 * 5 = 300 wraps to 44.
            ("grc.qpMaxResThresholdAdj", "44"),
        ] {
            assert_eq!(value(&lines, &format!("vqos[0].{name}")), Some(expected));
        }
        assert_eq!(value(&lines, "vqos[0].dfc.qpMaxResThresholdAdj"), None);
        assert_eq!(lines.len(), 17);
    }
}

#[test]
fn quality_limits_that_already_fit_are_left_alone() {
    let offer = |upper| sdp(&[("vqos[0].drc.upperQpThreshold", upper)]);
    let av1 = announce(CODEC_AV1, 3840, 2160);
    assert!(av1_quality_limits(&av1, &offer(50)).is_empty());
    assert!(!av1_quality_limits(&av1, &offer(49)).is_empty());
    assert!(!av1_quality_limits(&av1, "").is_empty());
    assert!(av1_quality_limits(&announce(CODEC_H265, 3840, 2160), &offer(39)).is_empty());
    assert!(av1_quality_limits(&announce(0, 3840, 2160), &offer(39)).is_empty());
}

const HDR_4K120: [(&str, u32); 7] = [
    (CODEC, CODEC_AV1),
    ("video[0].dynamicRangeMode", 1),
    ("video[0].bitDepth", 10),
    ("video[0].chromaFormat", 0),
    ("video[0].clientViewportWd", 3840),
    ("video[0].clientViewportHt", 2160),
    ("video[0].maxFPS", 120),
];
const AUTOMATIC: [(&str, u32); 4] = [
    ("video[0].contextType", 0),
    ("video[0].surfaceFormat", 0),
    ("video[0].dx9EnableNv12", 0),
    ("video[0].dx9EnableHdr", 0),
];

#[test]
fn hdr_capture_format_is_requested_for_4k120_hdr_only() {
    let offer = sdp(&AUTOMATIC);
    let lines = hdr_capture_format(&sdp(&HDR_4K120), &offer);
    assert_eq!(value(&lines, "video[0].dx9EnableNv12"), Some("1"));
    assert_eq!(value(&lines, "video[0].dx9EnableHdr"), Some("1"));
    let mut h265 = HDR_4K120;
    h265[0].1 = CODEC_H265;
    assert_eq!(hdr_capture_format(&sdp(&h265), &offer), lines);
    for (index, other) in [
        (0, 0),
        (1, 0),
        (2, 8),
        (3, 1),
        (4, 2560),
        (5, 1440),
        (6, 60),
    ] {
        let mut changed = HDR_4K120;
        changed[index].1 = other;
        assert!(
            hdr_capture_format(&sdp(&changed), &offer).is_empty(),
            "{:?}",
            changed[index]
        );
    }
}

#[test]
fn hdr_capture_format_never_overrules_an_explicit_choice() {
    let stream = sdp(&HDR_4K120);
    for index in 0..AUTOMATIC.len() {
        let mut explicit = AUTOMATIC;
        explicit[index].1 = 1;
        assert!(hdr_capture_format(&stream, &sdp(&explicit)).is_empty());
        let missing: Vec<_> = AUTOMATIC
            .into_iter()
            .filter(|entry| *entry != AUTOMATIC[index])
            .collect();
        assert!(hdr_capture_format(&stream, &sdp(&missing)).is_empty());
        let one = sdp(&AUTOMATIC[index..=index]);
        let signed = format!("{};;{one}", sdp(&AUTOMATIC));
        assert!(hdr_capture_format(&stream, &signed).is_empty());
        assert!(hdr_capture_format(&format!("{stream}{one}"), &sdp(&AUTOMATIC)).is_empty());
    }
}
