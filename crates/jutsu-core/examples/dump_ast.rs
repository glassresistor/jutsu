//! Dump the parsed Av tree for a template (dev tool to learn node layouts).
use _jutsu::lexer::{Config, tokenize};
use _jutsu::parser::{Av, RtParser};
use _jutsu::wrap::wrap_tokens;

fn dump(av: &Av, ind: usize) {
    let p = " ".repeat(ind);
    match av {
        Av::Node(name, ln, args) => {
            println!("{}{} [{} args] (line {:?})", p, name, args.len(), ln);
            for a in args { dump(a, ind + 2); }
        }
        Av::List(v) => { println!("{}[", p); for x in v { dump(x, ind + 2); } println!("{}]", p); }
        Av::Tuple(v) => { println!("{}(", p); for x in v { dump(x, ind + 2); } println!(")"); }
        Av::Join(v) => { println!("{}JOIN", p); for x in v { dump(x, ind + 2); } }
        Av::Str(s) => println!("{}\"{}\"", p, s),
        Av::Bool(b) => println!("{}{}", p, b),
        Av::NoneV => println!("{}None", p),
        Av::Val(v) => println!("{}VAL {:?}", p, v),
    }
}

fn main() {
    let mut toks_mode = false;
    let mut src_opt: Option<String> = None;
    for a in std::env::args().skip(1) {
        if a == "--toks" { toks_mode = true; } else { src_opt = Some(a); }
    }
    let src = src_opt.unwrap_or_else(|| "Hello {{ name }}!".into());
    let cfg = Config::default();
    match tokenize(&cfg, &src, None) {
        Ok(toks) => {
            if toks_mode {
                for t in &toks { println!("{:?}", t); }
                return;
            }
            let pt = wrap_tokens(&toks);
            match RtParser::new(pt, None).parse() {
                Ok(av) => dump(&av, 0),
                Err(e) => println!("PARSE ERR: {}", e.message),
            }
        }
        Err(e) => println!("LEX ERR: {:?}", e),
    }
}
