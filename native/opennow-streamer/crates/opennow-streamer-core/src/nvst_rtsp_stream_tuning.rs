//! Corrections ANNOUNCE makes to server offers that do not suit the stream it asks for.

use super::sdp_attribute;

const CODEC: &str = "vqos[0].bitStreamFormat";
const CODEC_H265: u32 = 1;
const CODEC_AV1: u32 = 2;

fn number(sdp: &str, name: &str) -> Option<u32> {
    sdp_attribute(sdp, name)?.parse().ok()
}

fn pixels(announce: &str) -> u64 {
    let side = |name| u64::from(number(announce, name).unwrap_or(0));
    side("video[0].clientViewportWd") * side("video[0].clientViewportHt")
}

/// Every correction for this ANNOUNCE, as attribute names and values.
pub(super) fn corrections(announce: &str, describe: &str) -> Vec<(String, String)> {
    let mut lines = av1_quality_limits(announce, describe);
    if cfg!(target_os = "linux") {
        lines.extend(hdr_capture_format(announce, describe));
    }
    lines
}

/// Quality limits for the server's three rate controllers, on the scale AV1 uses.
///
/// H.264 and H.265 count quantisation from 0 to 51, AV1 from 0 to 255. The server offers its
/// limits on the first scale whatever the codec, so with AV1 every frame looks far too coarse
/// to it, and it lowers frame rate and resolution to compensate. An offer above the H.26x
/// range is already meant for AV1 and stays untouched.
///
/// The names and values are the protocol's and have to match what the service expects.
fn av1_quality_limits(announce: &str, describe: &str) -> Vec<(String, String)> {
    const HIGHEST_H26X_OFFER: u32 = 49;
    if number(announce, CODEC) != Some(CODEC_AV1)
        || number(describe, "vqos[0].drc.upperQpThreshold")
            .is_some_and(|upper| upper > HIGHEST_H26X_OFFER)
    {
        return Vec::new();
    }
    let adaptive = if pixels(announce) >= 3_440 * 1_440 {
        200
    } else {
        180
    };
    // The frame-rate controller has its own names for the same limits.
    let mut lines = Vec::new();
    for (controller, upper, adaptive_upper, lower) in [
        (
            "drc",
            "upperQpThreshold",
            "minAdaptiveQpThreshold",
            "lowerQpThreshold",
        ),
        ("dfc", "qpMaxUpperLimit", "qpMinUpperLimit", "qpLowerLimit"),
        (
            "grc",
            "upperQpThreshold",
            "minAdaptiveQpThreshold",
            "lowerQpThreshold",
        ),
    ] {
        let name = |field: &str| format!("vqos[0].{controller}.{field}");
        for (field, value) in [
            (upper, 200),
            (adaptive_upper, adaptive),
            (lower, 100),
            ("minQpHeadroom", 20),
            ("qpCodecThresholdAdj", 0),
        ] {
            lines.push((name(field), value.to_string()));
        }
        // An adjustment is relative, so it is stretched to the longer scale. The field is one
        // byte wide on the wire and the service expects it to wrap.
        let adjustment = name("qpMaxResThresholdAdj");
        if let Some(offered) =
            number(describe, &adjustment).and_then(|value| u8::try_from(value).ok())
        {
            lines.push((adjustment, offered.wrapping_mul(5).to_string()));
        }
    }
    lines
}

/// Asks the server to capture 4K120 HDR in the encoder's own 10-bit format.
///
/// When the capture format is left open for this one mode, the server can repeat frames for a
/// moment at scene changes. Both switches are needed. They are set only when the server left
/// all four related choices at automatic, so a choice it signed or we made is never overruled.
fn hdr_capture_format(announce: &str, describe: &str) -> Vec<(String, String)> {
    const SWITCHES: [&str; 2] = ["video[0].dx9EnableNv12", "video[0].dx9EnableHdr"];
    const RELATED: [&str; 2] = ["video[0].contextType", "video[0].surfaceFormat"];
    let is_4k120_hdr = [
        ("video[0].dynamicRangeMode", 1),
        ("video[0].bitDepth", 10),
        ("video[0].chromaFormat", 0),
        ("video[0].clientViewportWd", 3_840),
        ("video[0].clientViewportHt", 2_160),
        ("video[0].maxFPS", 120),
    ]
    .into_iter()
    .all(|(name, wanted)| number(announce, name) == Some(wanted));
    if !is_4k120_hdr || !matches!(number(announce, CODEC), Some(CODEC_H265 | CODEC_AV1)) {
        return Vec::new();
    }
    // A DESCRIBE body is `offer ;; signed settings || upstream`.
    let server = describe.split("||").next().unwrap_or_default();
    let (offer, signed) = server.split_once(";;").unwrap_or((server, ""));
    let left_open = SWITCHES.iter().chain(&RELATED).all(|name| {
        number(offer, name) == Some(0)
            && sdp_attribute(signed, name).is_none()
            && sdp_attribute(announce, name).is_none()
    });
    if !left_open {
        return Vec::new();
    }
    SWITCHES
        .map(|name| (name.to_owned(), "1".to_owned()))
        .to_vec()
}

#[cfg(test)]
#[path = "nvst_rtsp_stream_tuning_tests.rs"]
mod tests;
