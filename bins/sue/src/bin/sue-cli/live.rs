//! Terminal access to the same opt-in, temporary browser source as Paint.
use std::{
    fs::File,
    io::{self, Read, Write},
    process::ExitCode,
};
use sue_core::{EntityId, SueFile};
use sue_paint::avatar::{Rig, Studio, live::Live};

pub(super) const USAGE: &str = "  avatar-live <drawing.sue> [--vmc 39539] [--picture UUID]  Serve a local browser source until Enter";

struct Options<'a> {
    path: &'a str,
    vmc: Option<u16>,
    picture: Option<EntityId>,
}
impl<'a> Options<'a> {
    fn parse(args: &'a [String]) -> Result<Self, String> {
        let Some((path, flags)) = args.split_first() else {
            return Err(USAGE.to_owned());
        };
        let mut options = Self {
            path,
            vmc: None,
            picture: None,
        };
        for option in flags.chunks(2) {
            let [flag, value] = option else {
                return Err(USAGE.to_owned());
            };
            match flag.as_str() {
                "--vmc" if options.vmc.is_none() => {
                    options.vmc = Some(
                        value
                            .parse::<u16>()
                            .ok()
                            .filter(|&p| p >= 1024)
                            .ok_or("Choose a VMC port from 1024 to 65535.")?,
                    );
                }
                "--picture" if options.picture.is_none() => {
                    options.picture =
                        Some(value.parse().map_err(|_| "Choose a valid picture UUID.")?)
                }
                _ => return Err(USAGE.to_owned()),
            }
        }
        Ok(options)
    }
}

fn load(path: &str) -> Result<sue_core::Arena, String> {
    const LIMIT: u64 = 512 * 1024 * 1024;
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mut data = Vec::new();
    file.take(LIMIT + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() as u64 > LIMIT {
        return Err("Use a project up to 512 MiB or open it in Paint.".into());
    }
    let project = SueFile::from_bytes(&data).map_err(|e| e.to_string())?;
    drop(data);
    project
        .arena_with_pixel_limit(&sue_model::registry(), LIMIT as usize)
        .map_err(|e| e.to_string())
}
fn start(options: Options<'_>) -> Result<Live, String> {
    let arena = load(options.path)?;
    let mut pictures = arena
        .iter()
        .filter_map(|(_, e)| sue_model::picture::is_picture(e).then_some(e.id()));
    let picture = if let Some(id) = options.picture {
        id
    } else {
        let p = pictures
            .next()
            .ok_or("Open a Sue drawing with avatar layers.")?;
        if let Some(other) = pictures.next() {
            return Err(format!(
                "Multiple pictures. Select one with --picture. The first two are {p} and {other}."
            ));
        }
        p
    };
    let rig = Rig::load(&arena, picture)?;
    let mut studio = Studio::capture(&arena, picture, &rig)?;
    Live::start(&mut studio, &rig, options.vmc)
}

fn serve(args: &[String]) -> Result<(), String> {
    let host = start(Options::parse(args)?)?;
    println!("Browser source  {}", host.url());
    if let Some(port) = host.vmc_port() {
        println!("VMC input  127.0.0.1:{port} (UDP)");
    }
    println!("Keep this window open while streaming. Press Enter to stop.");
    io::stdout().flush().map_err(|e| e.to_string())?;
    let mut line = String::new();
    io::stdin()
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    Ok(())
}
pub(super) fn run(args: &[String]) -> ExitCode {
    if matches!(args,[only] if only=="--help" || only=="-h") {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if let Err(error) = serve(args) {
        eprintln!("{error}");
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_only_explicit_tracking_and_no_partial_options() {
        let name = "star.sue".to_owned();
        assert!(
            Options::parse(std::slice::from_ref(&name))
                .unwrap()
                .vmc
                .is_none()
        );
        let args = [
            name.clone(),
            "--vmc".into(),
            "39539".into(),
            "--picture".into(),
            EntityId::new().to_string(),
        ];
        let o = Options::parse(&args).unwrap();
        assert_eq!(o.vmc, Some(39539));
        assert!(o.picture.is_some());
        assert!(Options::parse(&args[..4]).is_err());
        for invalid in ["0", "80", "65536", "localhost:39539"] {
            assert!(Options::parse(&[name.clone(), "--vmc".into(), invalid.into()]).is_err());
        }
    }
}
