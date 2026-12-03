//! sky130A's stack: where each layer sits and how thick it is, in microns
//! above the substrate, as magic extracts it (open_pdks,
//! `sky130/magic/sky130-extract.tech`, Apache-2.0; sky130A has no ReRAM,
//! so that file's second set). A layer's pins and labels are a sheet on
//! the top of its drawing; the rest (implants, area markers, boundaries)
//! have no height.

/// The layers drawn as solids: layer, datatype, bottom and thickness.
pub const SKY130: &[(u16, u16, f64, f64)] = &[
    (64, 18, -0.1, 0.1),     // dnwell
    (64, 20, 0.0, 0.2062),   // nwell
    (64, 44, 0.0, 0.2062),   // pwell
    (65, 20, 0.2062, 0.12),  // diff
    (65, 44, 0.2062, 0.12),  // tap
    (66, 20, 0.3262, 0.18),  // poly
    (66, 44, 0.3262, 0.61),  // licon1: diffusion to li1
    (67, 20, 0.9361, 0.10),  // li1
    (67, 44, 1.0361, 0.34),  // mcon
    (68, 20, 1.3761, 0.36),  // met1
    (68, 44, 1.7361, 0.27),  // via
    (69, 20, 2.0061, 0.36),  // met2
    (69, 44, 2.3661, 0.42),  // via2
    (70, 20, 2.7861, 0.845), // met3
    (70, 44, 3.6311, 0.39),  // via3
    (71, 20, 4.0211, 0.845), // met4
    (71, 44, 4.8661, 0.505), // via4
    (72, 20, 5.3711, 1.26),  // met5
];
