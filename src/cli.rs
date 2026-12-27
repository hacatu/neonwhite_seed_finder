#![cfg(feature = "cli")]
use anyhow::{Result as AResult, Ok as AOk, bail, anyhow};
use crate::{
	backend::{estimate_result_count, find_matching_seeds_cpu, get_shuffled_idxs},
	backend_opencl::{find_matching_seeds_gpu, try_setup_gpu},
	data::ALL_LEVELS,
	frontend::{guess_rules_from_description, guess_rush_from_abbr}
};

#[macro_export]
macro_rules! log_debug {
	($q:expr,$s:literal) => {if $q < 1 { eprint!("DEBUG: ");eprintln!($s) }};
	($q:expr,$s:literal,$($tts:tt)*) => {if $q < 1 { eprint!("DEBUG: ");eprintln!($s,$($tts)*) }}
}

#[macro_export]
macro_rules! log_info {
	($q:expr,$s:literal) => {if $q < 2 { eprint!("INFO: ");eprintln!($s) }};
	($q:expr,$s:literal,$($tts:tt)*) => {if $q < 2 { eprint!("INFO: ");eprintln!($s,$($tts)*) }}
}

#[macro_export]
macro_rules! log_warning {
	($q:expr,$s:literal) => {if $q < 3 { eprint!("WARNING: ");eprintln!($s) }};
	($q:expr,$s:literal,$($tts:tt)*) => {if $q < 3 { eprint!("WARNING: ");eprintln!($s,$($tts)*) }}
}

pub fn print_info() {
	println!("neonwhite_seed_finder");
	println!("Written by hacatu, based on existing seed finders by");
	println!("Grange Nagy (https://github.com/Grange-Nagy/neonwhite_seed_generator)");
	println!("Static (https://github.com/stxticOVFL/RushSeedSearcher)");
	println!("");
	println!("This seed finder supports gpu acceleration using opencl");
}

pub fn print_usage() {
	println!("The usage should be:");
	println!(" (1) neonwhite_seed_finder [help]");
	println!(" (2) neonwhite_seed_finder [<Rush Abbreviation> [simulate] <seed>");
	println!(" (3) neonwhite_seed_finder [<Rush Abbreviation>] [find] [<max count>] <description>");
	println!(" (4) neonwhite_seed_finder [<Rush Abbreviation>] [best] [<max count>] <stats file> // NYI");

	println!("where");
	println!(" - <Rush Abbreviation> is");
	println!("    (W)hite/(M)ikey/(Red)/(Y)ellow/(V)iolet");
	println!("    /(Reb)irth/(K)iller Inside/Only (S)hallow/The Old (Ci)ty");
	println!("    /The Burn That (Cu)res/(Co)venant/(Rec)koning/(Be)nediction/(A)pocrypha/The Third (Te)mple");
	println!("    /Thousand (P)ound Butterfly/(H)and of God");
	println!("    /(Ra)inbow/(Bo)ss");
	println!("   This is case insensitive, and an abbreviation like \"w\" can be used if it is unambiguous.");
	println!("   The abbreviation matching algorithm is the same as for level names,");
	println!("   and numbers with 0=white/mikey, 1 through 12=chapter rushes, 13 through 15=sidequest rushes");
	println!("   can be used");
	println!(" - <seed> should be a number s with 0 <= s < 2^31");
	println!(" - <max count> should be a number c with 1 <= c <= 2^31,");
	println!("   and it should not be large if you expect many valid results");
	println!(" - <description>: the rest of the input is recombined into one string,");
	println!("   with the following format (whitespace outside of level names is ignored):");
	println!("    DESCRIPTION: RULE (\"&\" RULE)*");
	println!("    RULE: SEQUENCE_RULE | SUBSET_RULE");
	println!("    SEQUENCE_RULE: INDEX?\":\"INDEX? \"=\" ID_LIST");
	println!("    SUBSET_RULE: INDEX?\":\"INDEX? \">\" ID_LIST");
	println!("    INDEX: <an index in the python style>");
	println!("    ID_LIST: ID (\",\" ID)*");
	println!("    ID: INDEX | <abbreviated name>");
	println!("   For example, to make the first 3 levels be the boss fights in order, we could do");
	println!("   \"neonwhite_seed_finder white find 1 0:3 = The Clocktower, The Third Temple, Absolution\"");
	println!("   or even");
	println!("   \"neonwhite_seed_finder w f :3=clock,ttt,abso\"");
	println!("   If we instead want the last 3 levels to be godspeed, waterworks, and movement");
	println!("   in any order, we could do");
	println!("   \"neonwhite_seed_finder w f -3:>godsp,water,move\"");
	println!("   Or if we want the first 10 levels to include");
	println!("   escalation, bouquet, breakthrough, and closer, we could do");
	println!("   \"neonwhite_seed_finder w f :10>esc,bouq,break,clos\"");
	println!("   etc");
	println!(" - <stats file> contains info about your average and standard deviation on different levels");
	println!("The subcommand (simulate or find) may also be abbreviated");
	println!("The program will try to re-group the arguments to one of the forms (1-4) and then");
	println!("print this message, simulate the rush, or find a seed with the given discription");
	println!("\"best\" is TODO, it will find the best seeds that put your most inconsistent stages first");
	println!("additional flags: -g=filter, -c, -q, -qq, -qqq");
	println!(" - \"-g=filter\": provide a filter for the GPU name, in case you have multiple gpus");
	println!("   and the first one that supports fp64 isn't the one you want to use.");
	println!("   NB: this doesn't force the seedfinder to use the GPU;");
	println!("   it still decides whether to use CPU/GPU based on (estimated matching seeds / max count).");
	println!("   If this is >= 100, the seedfinder just uses CPU because it's likely to find enough results");
	println!("   within only 20 million or so seeds.");
	println!("   To find a list of GPUs, look through the output for \"DEBUG: Found GPU: ...\"");
	println!("   NOT followed by \"Skipping GPU because it doesn't support fp64\" for a list,");
	println!("   eg on my computer I see");
	println!("   \"AMD Ryzen 9 7950X 16-Core Processor (radeonsi, raphael_mendocino, ACO, DRM 3.64, 7.3.7-zen1-1-zen)\"");
	println!("   and \"Intel(R) Arc(TM) B580 Graphics\".");
	println!("   The igpu does not support fp64, so it gets skipped, but if it did, I could use \"-g=B580\"");
	println!("   to force the seed finder to select the discrete graphics card.");
	println!(" - \"-c\": force the seedfinder to use the CPU always.  This is equivalent to \"-g=nOnsENse\".");
	println!("   When this flag is used, the seedfinder will still warn you if it wants to use GPU,");
	println!("   but it will run on the CPU.");
	println!(" - \"-q, -qq, -qqq\": quiet/reduced output.  Each quiet level removes some output:");
	println!("   \"-q\" removes \"DEBUG\", \"-qq\" also removes \"INFO\", and \"-qqq\" also removes \"WARNING\"");
}

pub fn extract_flags(mut args: Vec<String>) -> AResult<(Vec<String>, String, u8)> {
	let mut gpu_filter = None;
	let mut quiet_level = 0;
	args = args.into_iter().filter_map(|a|{
		if a.starts_with("-g=") {
			if gpu_filter.is_some() {
				Some(Err::<String, _>(anyhow!("Multiple gpu/cpu filters, just use one.")));
			}
			gpu_filter = Some(String::from(&a[3..]));
			None
		} else if a == "-c" {
			if gpu_filter.is_some() {
				Some(Err::<String, _>(anyhow!("Multiple gpu/cpu filters, just use one.")));
			}
			gpu_filter = Some(String::from("nOnsENse"));
			None
		} else if a.starts_with("-q") {
			let my_quiet = if a.len() < 5 {
				a.len()as u8-1
			} else {
				return Some(Err::<String, _>(anyhow!("Invalid quiet flag \"{a}\"")));
			};
			if quiet_level != 0 {
				Some(Err::<String, _>(anyhow!("Multiple quiet flags, just use one.")));
			}
			quiet_level = my_quiet;
			None
		} else {
			Some(AOk(a))
		}
	}).collect::<Result<_,_>>()?;
	AOk((args, gpu_filter.unwrap_or_default(), quiet_level))
}

pub fn try_simulate(args: Vec<String>) -> AResult<()> {
	let (args, _gpu_filter, quiet_level) = extract_flags(args)?;
	let (rush_abbr, seed) =
		if args.len() == 2 {
			(&args[1..1], &args[1])
		} else if let Some(s) = "help find best".split_whitespace().filter(|&s|s.starts_with(&args[args.len()-2])).next() {
			bail!("Bad subcommand format, looks like \"simulate\" but found \"{s}\"\nTry \"neonwhite_seed_finder help\" for details");
		} else if "simulate".starts_with(&args[args.len()-2]) {
			(&args[1..args.len()-2], &args[args.len()-1])
		} else {
			(&args[1..args.len()-1], &args[args.len()-1])
		};
	log_info!(quiet_level, "Simulating seed {seed}");
	let (rush_name, level_set) = guess_rush_from_abbr(rush_abbr)?;
	log_info!(quiet_level, "Using rush name \"{rush_name}\"");
	let seed = match i32::from_str_radix(seed.as_str(), 10) {
		Err(_) => bail!("Could not parse seed from \"{seed}\"\nTry \"neonwhite_seed_finder help\" for details"),
		Ok(s) if s < 0 => bail!("Seed should not be negative"),
		Ok(s) => s
	};
	let mut buf = Vec::with_capacity(level_set.len());
	get_shuffled_idxs(level_set.len()as _, seed, &mut buf);
	print!("[");
	for i in buf {
		print!("{}, ", ALL_LEVELS[level_set.iter().nth(i as _).unwrap()])
	}
	println!("]");
	AOk(())
}

pub fn try_find(args: Vec<String>) -> AResult<()> {
	let (args, gpu_filter, quiet_level) = extract_flags(args)?;
	let idx = args.iter().skip(1).take_while(|&s|!s.contains(":")).count() + 1;
	let have_count = idx > 1 && i32::from_str_radix(&args[idx-1], 10).is_ok();
	let have_subcommand = if idx > 1 {
		let i = if have_count { idx - 2 } else { idx - 1 };
		if let Some(s) = "help simulate best".split_whitespace().filter(|&s|s.starts_with(&args[i])).next() {
			bail!("Bad subcommand format, looks like \"find\" but found \"{s}\"\nTry \"neonwhite_seed_finder help\" for details");
		}
		"find".starts_with(&args[i])
	} else { false };
	log_info!(quiet_level, "Finding seeds");
	let (rush_abbr, count, description) = (
		&args[1..idx-have_count as usize-have_subcommand as usize],
		if have_count {i32::from_str_radix(&args[idx-1], 10).unwrap()} else {1},
		&args[idx..]
	);
	if count < 1 {
		bail!("Count {count} is too small, it should be at least 1");
	}
	let (rush_name, level_set) = guess_rush_from_abbr(rush_abbr)?;
	log_info!(quiet_level, "Using rush name \"{rush_name}\", keeping up to {count} result(s)");
	let rules = guess_rules_from_description(description, level_set)?;
	let estimated_result_count = estimate_result_count(level_set.len(), &rules);
	let want_gpu = estimated_result_count as i32/count < 100;
	log_info!(quiet_level, "estimated result count: {estimated_result_count}; {}", if want_gpu { "trying to use GPU" } else { "using CPU" });
	if want_gpu && let Some(gpu) = try_setup_gpu(gpu_filter, quiet_level)? {
		// TODO: dropping the gpu buffers immediately is fine for a one-shot cli, but in a batch mode cli or gui
		// we should cache it
		let it = find_matching_seeds_gpu(level_set.len(), count as _, &rules, &gpu)?;
		print!("[");
		for s in it { print!("{s},"); }
		println!("]");
		return AOk(());
	}
	if want_gpu {
		log_warning!(quiet_level, "No GPU found but estimated result count is small.  A full search of all 2^31 seeds could take a few minutes.");
	}
	let it = find_matching_seeds_cpu(level_set.len(), count as _, &rules)?;
	print!("[");
	for s in it { print!("{s},"); }
	println!("]");
	AOk(())
}

pub fn try_best(_args: Vec<String>) -> AResult<()> {
	todo!("Finding best seeds for reset efficiency is not yet implemented")
}

