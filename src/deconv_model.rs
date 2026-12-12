//! Derives the faster upsampling graph from the pinned GraXpert object model.
//!
//! Copy protobuf fields unrelated to the rewrite verbatim. This preserves the
//! model's metadata, other operators, inputs, and ONNX conventions without
//! introducing a protobuf generator or a dependency on Python.

use std::io::Write;

use crate::error::{Result, StageError};

const UPSCALERS: [(&str, usize); 5] = [
    ("/up_layers.0/upscale/ConvTranspose", 1024),
    ("/up_layers.1/upscale/ConvTranspose", 512),
    ("/up_layers.2/upscale/ConvTranspose", 256),
    ("/up_layers.3/upscale/ConvTranspose", 128),
    ("/up_layers.4/upscale/ConvTranspose", 64),
];
const PHASES: [(usize, usize); 4] = [(0, 0), (0, 1), (1, 0), (1, 1)];
const FLOAT: u64 = 1; // ONNX TensorProto.DataType.FLOAT

fn invalid() -> StageError {
    StageError::new("unexpected ONNX layout in GraXpert deconvolution model")
}

#[derive(Clone, Copy)]
struct Field<'a> {
    tag: u64,
    payload: &'a [u8],
    encoded: &'a [u8],
}

impl<'a> Field<'a> {
    fn number(self) -> u64 {
        self.tag >> 3
    }

    fn bytes(self) -> Result<&'a [u8]> {
        (self.tag & 7 == 2)
            .then_some(self.payload)
            .ok_or_else(invalid)
    }

    fn integer(self) -> Result<u64> {
        if self.tag & 7 != 0 {
            return Err(invalid());
        }
        let mut payload = self.payload;
        take_varint(&mut payload)
    }

    fn text(self) -> Result<&'a str> {
        std::str::from_utf8(self.bytes()?).map_err(|_| invalid())
    }
}

fn take_varint(input: &mut &[u8]) -> Result<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let (&byte, tail) = input.split_first().ok_or_else(invalid)?;
        *input = tail;
        if shift == 63 && byte > 1 {
            return Err(invalid());
        }
        value |= u64::from(byte & 127) << shift;
        if byte < 128 {
            return Ok(value);
        }
    }
    Err(invalid())
}

fn fields(mut input: &[u8]) -> Result<Vec<Field<'_>>> {
    let mut result = Vec::new();
    while !input.is_empty() {
        let start = input;
        let tag = take_varint(&mut input)?;
        if tag >> 3 == 0 {
            return Err(invalid());
        }
        let len = match tag & 7 {
            0 => {
                let mut rest = input;
                take_varint(&mut rest)?;
                input.len() - rest.len()
            }
            1 => 8,
            2 => usize::try_from(take_varint(&mut input)?).map_err(|_| invalid())?,
            5 => 4,
            _ => return Err(invalid()),
        };
        let payload = input.get(..len).ok_or_else(invalid)?;
        input = &input[len..];
        result.push(Field {
            tag,
            payload,
            encoded: &start[..start.len() - input.len()],
        });
    }
    Ok(result)
}

fn one<'a>(fields: &[Field<'a>], number: u64) -> Result<Field<'a>> {
    let mut matches = fields.iter().filter(|f| f.number() == number);
    let first = *matches.next().ok_or_else(invalid)?;
    if matches.next().is_some() {
        return Err(invalid());
    }
    Ok(first)
}

fn integers(fields: &[Field<'_>], number: u64) -> Result<Vec<u64>> {
    let mut values = Vec::new();
    for field in fields.iter().filter(|f| f.number() == number) {
        if field.tag & 7 == 2 {
            let mut data = field.payload;
            while !data.is_empty() {
                values.push(take_varint(&mut data)?);
            }
        } else {
            values.push(field.integer()?);
        }
    }
    Ok(values)
}

fn varint(mut v: u64, out: &mut Vec<u8>) {
    while v >= 128 {
        out.push((v as u8 & 127) | 128);
        v >>= 7;
    }
    out.push(v as u8);
}

fn int(number: u64, v: u64, out: &mut Vec<u8>) {
    varint(number << 3, out);
    varint(v, out);
}

fn bytes(number: u64, data: &[u8], out: &mut Vec<u8>) {
    varint((number << 3) | 2, out);
    varint(data.len() as u64, out);
    out.extend_from_slice(data);
}

enum Attribute<'a> {
    Int(u64),
    Ints(&'a [u64]),
    String(&'a str),
}

fn node(
    graph: &mut Vec<u8>,
    name: &str,
    op: &str,
    inputs: &[&str],
    output: &str,
    attrs: &[(&str, Attribute<'_>)],
) {
    let mut message = Vec::new();
    for input in inputs {
        bytes(1, input.as_bytes(), &mut message);
    }
    bytes(2, output.as_bytes(), &mut message);
    bytes(3, name.as_bytes(), &mut message);
    bytes(4, op.as_bytes(), &mut message);
    for (key, attr) in attrs {
        let mut attribute = Vec::new();
        bytes(1, key.as_bytes(), &mut attribute);
        let ty = match *attr {
            Attribute::Int(value) => {
                int(3, value, &mut attribute);
                2
            }
            Attribute::Ints(values) => {
                for &value in values {
                    int(8, value, &mut attribute);
                }
                7
            }
            Attribute::String(value) => {
                bytes(4, value.as_bytes(), &mut attribute);
                3
            }
        };
        int(20, ty, &mut attribute);
        bytes(5, &attribute, &mut message);
    }
    bytes(1, &message, graph);
}

struct Layer<'a> {
    name: &'a str,
    channels: usize,
    input: &'a str,
    output: &'a str,
    weight: &'a str,
    bias: &'a str,
}

impl Layer<'_> {
    fn phase_weight(&self, phase: usize) -> String {
        format!("{}/polyphase/weight{phase}", self.name)
    }

    fn write_nodes(&self, out: &mut Vec<u8>) {
        let prefix = format!("{}/polyphase", self.name);
        let mut phases = Vec::with_capacity(4);
        for (phase, (py, px)) in PHASES.into_iter().enumerate() {
            let name = format!("{prefix}/conv{phase}");
            let output = format!("{name}_output");
            node(
                out,
                &name,
                "Conv",
                &[self.input, &self.phase_weight(phase), self.bias],
                &output,
                &[
                    ("kernel_shape", Attribute::Ints(&[2, 2])),
                    (
                        "pads",
                        Attribute::Ints(&[(1 - py) as u64, (1 - px) as u64, py as u64, px as u64]),
                    ),
                ],
            );
            phases.push(output);
        }
        let joined = format!("{prefix}/join_output");
        let phase_inputs: Vec<&str> = phases.iter().map(String::as_str).collect();
        node(
            out,
            &format!("{prefix}/join"),
            "Concat",
            &phase_inputs,
            &joined,
            &[("axis", Attribute::Int(1))],
        );
        node(
            out,
            &format!("{prefix}/shuffle"),
            "DepthToSpace",
            &[&joined],
            self.output,
            &[
                ("blocksize", Attribute::Int(2)),
                ("mode", Attribute::String("DCR")),
            ],
        );
    }
}

/// ONNX ConvTranspose weights are [input, output, height, width]. Each Conv
/// takes one of the four output phases with the channel axes swapped. The
/// taps reverse because ONNX Conv applies correlation to its input window.
fn phase_weights(raw: &[u8], channels: usize, py: usize, px: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len() / 4);
    for output in 0..channels {
        for input in 0..channels {
            let kernel = (input * channels + output) * 16;
            for ky in [3 - py, 1 - py] {
                for kx in [3 - px, 1 - px] {
                    let offset = (kernel + ky * 4 + kx) * 4;
                    out.extend_from_slice(&raw[offset..offset + 4]);
                }
            }
        }
    }
    out
}

fn rewrite_graph(data: &[u8]) -> Result<Vec<u8>> {
    const SHAPE_ATTRS: [(&str, &[u64]); 4] = [
        ("dilations", &[1, 1]),
        ("kernel_shape", &[4, 4]),
        ("pads", &[1, 1, 1, 1]),
        ("strides", &[2, 2]),
    ];
    let graph = fields(data)?;
    let mut layers = Vec::with_capacity(UPSCALERS.len());
    for (position, field) in graph.iter().enumerate().filter(|(_, f)| f.number() == 1) {
        let node = fields(field.bytes()?)?;
        if one(&node, 4)?.text()? != "ConvTranspose" {
            continue;
        }
        let name = one(&node, 3)?.text()?;
        let channels = UPSCALERS
            .iter()
            .find(|(n, _)| *n == name)
            .ok_or_else(invalid)?
            .1;
        if layers
            .iter()
            .any(|(_, layer): &(usize, Layer<'_>)| layer.name == name)
        {
            return Err(invalid());
        }
        let attrs = node
            .iter()
            .filter(|f| f.number() == 5)
            .map(|f| {
                let a = fields(f.bytes()?)?;
                Ok((one(&a, 1)?.text()?, a))
            })
            .collect::<Result<Vec<_>>>()?;
        if attrs.len() != 5 {
            return Err(invalid());
        }
        let attr = |key| {
            attrs
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, f)| f.as_slice())
                .ok_or_else(invalid)
        };
        for (key, expected) in SHAPE_ATTRS {
            if integers(attr(key)?, 8)? != expected {
                return Err(invalid());
            }
        }
        if one(attr("group")?, 3)?.integer()? != 1 {
            return Err(invalid());
        }
        let input = node
            .iter()
            .filter(|f| f.number() == 1)
            .map(|f| f.text())
            .collect::<Result<Vec<_>>>()?;
        let &[input, weight, bias] = input.as_slice() else {
            return Err(invalid());
        };
        layers.push((
            position,
            Layer {
                name,
                channels,
                input,
                weight,
                bias,
                output: one(&node, 2)?.text()?,
            },
        ));
    }
    if layers.len() != UPSCALERS.len() {
        return Err(invalid());
    }

    let mut out = Vec::with_capacity(data.len() + 16_384);
    let mut converted = 0;
    for (position, field) in graph.iter().enumerate() {
        if let Some((_, layer)) = layers.iter().find(|(i, _)| *i == position) {
            layer.write_nodes(&mut out);
            continue;
        }
        if field.number() == 5 {
            let tensor = fields(field.bytes()?)?;
            let name = one(&tensor, 8)?.text()?;
            if let Some((_, layer)) = layers.iter().find(|(_, layer)| layer.weight == name) {
                let c = layer.channels as u64;
                let raw = one(&tensor, 9)?.bytes()?;
                if integers(&tensor, 1)? != [c, c, 4, 4]
                    || one(&tensor, 2)?.integer()? != FLOAT
                    || raw.len() != (c * c * 16 * 4) as usize
                {
                    return Err(invalid());
                }
                for (phase, (py, px)) in PHASES.into_iter().enumerate() {
                    let mut init = Vec::with_capacity(raw.len() / 4 + 128);
                    for dim in [c, c, 2, 2] {
                        int(1, dim, &mut init);
                    }
                    int(2, FLOAT, &mut init);
                    bytes(8, layer.phase_weight(phase).as_bytes(), &mut init);
                    bytes(9, &phase_weights(raw, layer.channels, py, px), &mut init);
                    bytes(5, &init, &mut out);
                }
                converted += 1;
                continue;
            }
        }
        out.extend_from_slice(field.encoded);
    }
    if converted != UPSCALERS.len() {
        return Err(invalid());
    }
    Ok(out)
}

/// The caller checks the upstream model hash before rewriting.
pub(crate) fn rewrite(input: &[u8], writer: &mut impl Write) -> Result<()> {
    let model = fields(input)?;
    let graph = rewrite_graph(one(&model, 7)?.bytes()?)?;
    for field in model {
        if field.number() == 7 {
            let mut header = Vec::with_capacity(6);
            varint((7 << 3) | 2, &mut header);
            varint(graph.len() as u64, &mut header);
            writer.write_all(&header)?;
            writer.write_all(&graph)?;
        } else {
            writer.write_all(field.encoded)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // No network access. Run after installing the pinned upstream model.
    #[test]
    #[ignore = "requires a local GraXpert object deconvolution model"]
    fn deconv_cpu_parity() {
        use ort::{session::Session, value::TensorRef};
        use sha2::{Digest, Sha256};
        let source = std::fs::read(crate::paths::deconv_model_path()).unwrap();
        assert_eq!(hex::encode(Sha256::digest(&source)), crate::models::DECONV_SHA256);
        let mut derived = Vec::new();
        rewrite(&source, &mut derived).unwrap();
        assert_eq!(hex::encode(Sha256::digest(&derived)), crate::models::DERIVED_SHA256);

        let pixels: Vec<f32> = (0..3 * 512 * 512).map(|i| {
            if i / (512 * 512) == 2 {
                if i % (512 * 512) == 255 * 512 + 256 { 1.0 } else { 0.0 }
            } else if i % 512 == 0 || i / 512 % 512 == 511 {
                0.9
            } else {
                (((i as u64 * 1664525 + 1013904223) % 65536) as f32 / 65536.0 - 0.5) * 0.3
            }
        }).collect();
        let params = [0.3f32, 0.5, 0.3, 0.5, 0.6, 0.9];
        let predict = |model: &[u8]| {
            let mut session = Session::builder().unwrap()
                .with_intra_threads(4).unwrap()
                .with_dimension_override("batch_size", 3).unwrap()
                .commit_from_memory(model).unwrap();
            let x = TensorRef::from_array_view(([3usize, 1, 512, 512], pixels.as_slice())).unwrap();
            let p = TensorRef::from_array_view(([3usize, 2], params.as_slice())).unwrap();
            let out = session.run(ort::inputs!["gen_input_image" => x, "params" => p]).unwrap();
            let (shape, values) = out[0].try_extract_tensor::<f32>().unwrap();
            assert_eq!(&shape[..], &[3, 1, 512, 512]);
            assert!(values.iter().all(|v| v.is_finite()));
            values.to_vec()
        };
        let original = predict(&source);
        let rewritten = predict(&derived);
        let max = original.iter().zip(rewritten).map(|(x, y)| (x - y).abs()).fold(0f32, f32::max);
        println!("maximum absolute CPU difference {max}");
        assert!(max <= 1e-5);
    }

    #[test]
    fn phase_weights_reorder_channels_and_reverse_taps() {
        let weight: Vec<u8> = (0u32..64).flat_map(u32::to_le_bytes).collect();
        let p: Vec<u32> = phase_weights(&weight, 2, 0, 1)
            .chunks_exact(4)
            .map(|v| u32::from_le_bytes(v.try_into().unwrap()))
            .collect();
        assert_eq!(
            p,
            [14, 12, 6, 4, 46, 44, 38, 36, 30, 28, 22, 20, 62, 60, 54, 52]
        );
    }

    #[test]
    fn malformed_wire_messages_fail() {
        assert!(fields(&[58, 4, 0, 0]).is_err());
        assert!(fields(&[8, 128, 128]).is_err());
        assert!(rewrite(&[58, 0], &mut Vec::new()).is_err());
    }
}
