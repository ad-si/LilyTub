//! Command-line option parsing (flower/getopt-long.cc).
//!
//! Options end at the first argument that is not an option; long options
//! may be abbreviated and match the first table entry they are a prefix of.

#[derive(Clone, Copy, Debug)]
pub struct LongOption {
    /// Name of the argument in the help text, if the option takes one.
    pub take_arg: Option<&'static str>,
    pub longname: Option<&'static str>,
    pub shortname: Option<char>,
    pub help: &'static str,
}

impl LongOption {
    pub const fn new(
        take_arg: Option<&'static str>,
        longname: Option<&'static str>,
        shortname: Option<char>,
        help: &'static str,
    ) -> LongOption {
        LongOption { take_arg, longname, shortname, help }
    }

    /// E.g. `-o, --output`.
    pub fn describe(&self) -> String {
        let mut s = String::new();
        if let Some(c) = self.shortname {
            s.push('-');
            s.push(c);
        }
        if self.shortname.is_some() && self.longname.is_some() {
            s.push_str(", ");
        }
        if let Some(l) = self.longname {
            s.push_str("--");
            s.push_str(l);
        }
        s
    }

    fn str_for_help(&self) -> String {
        let mut s = match self.shortname {
            Some(c) => format!("-{c}"),
            None => "  ".to_owned(),
        };
        s.push_str(if self.shortname.is_some() && self.longname.is_some() { ", " } else { "  " });
        if let Some(l) = self.longname {
            s.push_str("--");
            s.push_str(l);
        }
        if let Some(arg) = self.take_arg {
            s.push(if self.longname.is_some() { '=' } else { ' ' });
            s.push_str(arg);
        }
        s
    }
}

const EXTRA_SPACES: usize = 5;

/// The option table as shown by `--help`.
pub fn table_string(options: &[LongOption]) -> String {
    let wid = options.iter().map(|o| o.str_for_help().chars().count()).max().unwrap_or(0);
    let mut out = String::new();
    for o in options {
        let mut s = format!("  {}", o.str_for_help());
        let len = s.chars().count();
        s.push_str(&" ".repeat((wid + EXTRA_SPACES).saturating_sub(len)));
        let help = o.help.replace('\n', &format!("\n{}", " ".repeat(wid + EXTRA_SPACES + 2)));
        out.push_str(&s);
        out.push_str(&help);
        out.push('\n');
    }
    out
}

#[derive(Debug, PartialEq, Eq)]
pub enum OptionError {
    ArgumentExpected(String),
    NoArgumentExpected(String),
    UnknownOption(String),
}

impl std::fmt::Display for OptionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OptionError::ArgumentExpected(o) => write!(f, "option `{o}' requires an argument"),
            OptionError::NoArgumentExpected(o) => write!(f, "option `{o}' does not allow an argument"),
            OptionError::UnknownOption(o) => write!(f, "unrecognized option: `{o}'"),
        }
    }
}

pub struct GetoptLong<'a> {
    options: &'a [LongOption],
    /// The arguments, including the program name at index 0.
    args: Vec<Vec<char>>,
    array_index: usize,
    argument_index: usize,
}

impl<'a> GetoptLong<'a> {
    pub fn new(args: &[String], options: &'a [LongOption]) -> GetoptLong<'a> {
        GetoptLong { options, args: args.iter().map(|a| a.chars().collect()).collect(), array_index: 1, argument_index: 0 }
    }

    fn ok(&self) -> bool {
        self.array_index < self.args.len()
    }

    fn arg_string(&self, index: usize, from: usize) -> Option<String> {
        self.args.get(index).map(|a| a[from.min(a.len())..].iter().collect())
    }

    fn parse_long(&mut self) -> Result<(&'a LongOption, Option<String>), OptionError> {
        let whole: String = self.arg_string(self.array_index, 0).unwrap();
        let optnm = &whole[2..];
        let (name, inline) = match optnm.split_once('=') {
            Some((n, v)) => (n, Some(v.to_owned())),
            None => (optnm, None),
        };
        let Some(found) = self.options.iter().find(|o| o.longname.is_some_and(|l| l.starts_with(name))) else {
            return Err(OptionError::UnknownOption(whole));
        };
        self.array_index += 1;
        self.argument_index = 0;
        if found.take_arg.is_some() {
            let value = match inline {
                Some(v) => Some(v),
                None => {
                    let v = self.arg_string(self.array_index, 0);
                    self.array_index += 1;
                    v
                }
            };
            match value {
                Some(v) => Ok((found, Some(v))),
                None => Err(OptionError::ArgumentExpected(found.describe())),
            }
        } else if inline.is_some() {
            Err(OptionError::NoArgumentExpected(found.describe()))
        } else {
            Ok((found, None))
        }
    }

    fn parse_short(&mut self) -> Result<(&'a LongOption, Option<String>), OptionError> {
        let c = self.args[self.array_index][self.argument_index];
        let Some(found) = self.options.iter().find(|o| o.shortname == Some(c)) else {
            return Err(OptionError::UnknownOption(format!("-{c}")));
        };
        self.argument_index += 1;
        if found.take_arg.is_none() {
            return Ok((found, None));
        }
        let mut value = self.arg_string(self.array_index, self.argument_index);
        self.array_index += 1;
        self.argument_index = 0;
        if value.as_deref() == Some("") {
            value = self.arg_string(self.array_index, 0);
            self.array_index += 1;
        }
        match value {
            Some(v) => Ok((found, Some(v))),
            None => Err(OptionError::ArgumentExpected(found.describe())),
        }
    }

    /// The next option with its argument; `None` once the options end.
    pub fn next_option(&mut self) -> Option<Result<(&'a LongOption, Option<String>), OptionError>> {
        if !self.ok() {
            return None;
        }
        // Skip past exhausted clusters of short options.
        while self.array_index < self.args.len() && self.argument_index >= self.args[self.array_index].len() {
            self.array_index += 1;
            self.argument_index = 0;
        }
        if !self.ok() {
            return None;
        }
        if self.argument_index > 0 {
            return Some(self.parse_short());
        }
        let argument = &self.args[self.array_index];
        if argument.first() != Some(&'-') {
            return None;
        }
        if argument.get(1) == Some(&'-') {
            // "--" alone ends the options and is left as an argument.
            if argument.len() > 2 { Some(self.parse_long()) } else { None }
        } else if argument.len() > 1 {
            self.argument_index = 1;
            Some(self.parse_short())
        } else {
            None
        }
    }

    /// The next non-option argument.
    pub fn get_next_arg(&mut self) -> Option<String> {
        let a = self.arg_string(self.array_index, self.argument_index)?;
        self.array_index += 1;
        self.argument_index = 0;
        Some(a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPTIONS: &[LongOption] = &[
        LongOption::new(Some("FORMATs"), Some("formats"), Some('f'), "dump FORMAT"),
        LongOption::new(None, Some("pdf"), None, "generate PDF"),
        LongOption::new(Some("FILE"), Some("output"), Some('o'), "write output\nto FILE"),
        LongOption::new(None, Some("silent"), Some('s'), "quiet"),
        LongOption::new(None, Some("verbose"), Some('V'), "verbose"),
    ];

    fn parse(args: &[&str]) -> (Vec<(String, Option<String>)>, Vec<String>) {
        let args: Vec<String> = std::iter::once("prog").chain(args.iter().copied()).map(str::to_owned).collect();
        let mut getopt = GetoptLong::new(&args, OPTIONS);
        let mut seen = Vec::new();
        while let Some(result) = getopt.next_option() {
            let (opt, value) = result.unwrap();
            seen.push((opt.describe(), value));
        }
        let mut rest = Vec::new();
        while let Some(a) = getopt.get_next_arg() {
            rest.push(a);
        }
        (seen, rest)
    }

    #[test]
    fn options_and_arguments() {
        let (seen, rest) = parse(&["-sV", "-ofoo", "-o", "bar", "--output=baz", "--out", "qux", "--pdf", "a.ly", "-s"]);
        let values: Vec<Option<&str>> = seen.iter().map(|(_, v)| v.as_deref()).collect();
        assert_eq!(values, [None, None, Some("foo"), Some("bar"), Some("baz"), Some("qux"), None]);
        assert_eq!(seen[0].0, "-s, --silent");
        assert_eq!(seen[6].0, "--pdf");
        // Options end at the first plain argument.
        assert_eq!(rest, ["a.ly", "-s"]);
    }

    #[test]
    fn errors() {
        let args: Vec<String> = ["prog", "--bogus"].map(str::to_owned).to_vec();
        assert_eq!(GetoptLong::new(&args, OPTIONS).next_option().unwrap().unwrap_err(), OptionError::UnknownOption("--bogus".to_owned()));
        let args: Vec<String> = ["prog", "-o"].map(str::to_owned).to_vec();
        assert!(matches!(GetoptLong::new(&args, OPTIONS).next_option(), Some(Err(OptionError::ArgumentExpected(_)))));
        let args: Vec<String> = ["prog", "--pdf=x"].map(str::to_owned).to_vec();
        assert!(matches!(GetoptLong::new(&args, OPTIONS).next_option(), Some(Err(OptionError::NoArgumentExpected(_)))));
    }

    #[test]
    fn help_table() {
        let table = table_string(OPTIONS);
        // The first line of a help text starts two columns before its
        // continuation lines, as in upstream's table.
        assert!(table.starts_with("  -f, --formats=FORMATs   dump FORMAT\n"));
        assert!(table.contains("  -o, --output=FILE       write output\n                            to FILE\n"));
    }
}
