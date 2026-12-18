//! Offline adapter half of tools/compare-hfw. No desktop, preset store or printer.
use std::{env, fs, path::PathBuf};

use hfw_config::PrinterConfig;
use nextlayer_core::{Bed, Document, LoadedObject, LoadedPlate, Placement};
use nextlayer_hfw::slice::{Profile, slice_document};
use nextlayer_hfw::{load_model, project};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args_os().skip(1).map(PathBuf::from).collect();
    let [config, model, output] = args.as_slice() else {
        return Err("usage: compare_plate PROFILE MODEL NEW_DIRECTORY".into());
    };
    fs::create_dir(output)?;
    let profile = Profile::from_config(PrinterConfig::load(config)?)?;
    let (width, depth) = profile.bed_mm()?;
    let bed = Bed::new(width, depth).with_margin(profile.plate_margin_mm());
    let mesh = load_model(model)?;
    let name = model
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or("invalid model name")?;

    // Match the viewport: centre the mesh in the document before slicing.
    let mut offset = bed.centre_at(-mesh.min_mm[2]);
    offset.x -= (mesh.min_mm[0] + mesh.max_mm[0]) * 0.5;
    offset.y -= (mesh.min_mm[1] + mesh.max_mm[1]) * 0.5;
    let pose = Placement::translated(offset);
    let mut document = Document::new();
    document.set_bed(bed);
    document.add_placed(name, mesh, pose);
    let first = slice_document(&document, &profile)?;
    fs::write(output.join("app.gcode"), &first.gcode)?;
    assert!(first.is_verified(), "{:?}", first.report.errors);
    assert_eq!(first.toolpath.layer_count(), first.layers);
    println!(
        "{name}: {pose:?}, {} layers, {:.1} mm filament, warnings: {:?}",
        first.layers, first.filament_mm, first.report.warnings
    );

    // Reapply the same resolved profile. This does not test preset restoration.
    let path = output.join("native.3mf");
    assert_eq!(
        project::save_document(&document, profile.settings(), &path, None)?,
        1
    );
    let opened = project::open_document(&path, profile.settings())?;
    assert_eq!(opened.plates.len(), 1);
    let mut reopened = Document::new();
    let plates = opened
        .plates
        .into_iter()
        .map(|plate| LoadedPlate {
            name: plate.name,
            bed: plate.bed,
            locked: plate.locked,
            objects: plate
                .objects
                .into_iter()
                .map(|object| LoadedObject {
                    name: object.name,
                    mesh: object.mesh,
                    visible: object.visible,
                    placement: object.placement,
                    settings: object.settings,
                })
                .collect(),
        })
        .collect();
    assert!(reopened.load_plates(plates));
    assert_eq!(reopened.bed(), bed);
    assert_eq!(reopened.objects().len(), 1);
    let saved = &reopened.objects()[0];
    assert_eq!(saved.name, name);
    assert_eq!(saved.placement, pose);
    assert_eq!(saved.settings, document.objects()[0].settings);
    let again = slice_document(&reopened, &profile)?;
    fs::write(output.join("reopened.gcode"), &again.gcode)?;
    assert!(again.is_verified(), "{:?}", again.report.errors);
    assert_eq!(first.report.warnings, again.report.warnings);
    assert!(
        first.toolpath == again.toolpath,
        "preview changed on reopen"
    );
    assert!(first.gcode == again.gcode, "export changed on reopen");
    Ok(())
}
