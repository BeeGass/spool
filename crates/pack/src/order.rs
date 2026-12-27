//! Puts functions that are alike next to each other. Brotli says in fewer bits what it has seen just now than
//! what it saw long ago, so the program gets a twentieth smaller on the way. What it does stays the same.

use std::collections::BTreeMap;
use std::convert::Infallible;

use wasm_encoder::reencode::{Error, Reencode, utils};
use wasm_encoder::{
    CodeSection, ElementSection, ExportSection, FunctionSection, GlobalSection, Module, RawSection,
    StartSection,
};
use wasmparser::{FunctionBody, Parser, Payload, TypeRef};

type Trouble = Error<Infallible>;

/// The functions of a program in their old order.
#[derive(Default)]
struct Functions<'a> {
    /// Those that the browser gives come first, and keep their numbers.
    imported: u32,
    /// What each of the others takes and returns, by number.
    kinds: Vec<u32>,
    bodies: Vec<FunctionBody<'a>>,
}

impl<'a> Functions<'a> {
    fn read(program: &'a [u8]) -> Result<Self, Trouble> {
        let mut functions = Self::default();
        for part in Parser::new(0).parse_all(program) {
            match part? {
                Payload::ImportSection(imports) => {
                    for import in imports.into_imports() {
                        if matches!(import?.ty, TypeRef::Func(_)) {
                            functions.imported += 1;
                        }
                    }
                }
                Payload::FunctionSection(kinds) => {
                    functions.kinds = kinds.into_iter().collect::<Result<_, _>>()?;
                }
                Payload::CodeSectionEntry(body) => functions.bodies.push(body),
                _ => {}
            }
        }
        Ok(functions)
    }
}

/// All pieces of four bytes that a function has.
fn pieces(body: &[u8]) -> Vec<u32> {
    let pieces = body.array_windows().map(|four| u32::from_le_bytes(*four));
    let mut pieces: Vec<u32> = pieces.collect();
    pieces.sort_unstable();
    pieces.dedup();
    pieces
}

/// How many pieces two functions have in common.
fn common(mut one: &[u32], mut other: &[u32]) -> usize {
    let mut common = 0;
    while let ([a, ones @ ..], [b, others @ ..]) = (one, other) {
        if a <= b {
            one = ones;
        }
        if b <= a {
            other = others;
        }
        common += usize::from(a == b);
    }
    common
}

/// Begins with the shortest of these functions, and goes on each time to the one that has most in common with
/// the last.
fn chain(mut left: Vec<usize>, pieces: &[Vec<u32>]) -> Vec<usize> {
    left.sort_by_key(|&function| std::cmp::Reverse(pieces[function].len()));
    let mut chain = Vec::with_capacity(left.len());
    let mut next = left.pop();
    while let Some(last) = next {
        chain.push(last);
        let mut best = (f64::NEG_INFINITY, 0);
        for (at, &function) in left.iter().enumerate() {
            let (one, other) = (&pieces[last], &pieces[function]);
            let [least, most] = [one.len().min(other.len()), one.len().max(other.len())]
                .map(|size| size.max(1) as f64);
            // Of two that have equally much in common, the one of the same size comes first.
            let size = 0.02 * least / most;
            if least / most + size <= best.0 {
                continue;
            }
            let common = common(one, other) as f64;
            let alike = common / (least + most - common) + size;
            if alike > best.0 {
                best = (alike, at);
            }
        }
        next = (!left.is_empty()).then(|| left.swap_remove(best.1));
    }
    chain
}

/// The new order, as old places. Functions that take and return the same stay together.
fn order(functions: &Functions<'_>) -> Vec<usize> {
    let bodies = functions.bodies.iter();
    let pieces: Vec<Vec<u32>> = bodies.map(|body| pieces(body.as_bytes())).collect();
    let mut kinds: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for (function, &kind) in functions.kinds.iter().enumerate() {
        kinds.entry(kind).or_default().push(function);
    }
    let chains = kinds.into_values().map(|members| chain(members, &pieces));
    chains.collect::<Vec<_>>().concat()
}

/// Old numbers of functions to new ones.
struct Numbers(Vec<u32>);

impl Reencode for Numbers {
    type Error = Infallible;

    fn function_index(&mut self, function: u32) -> Result<u32, Trouble> {
        Ok(self.0[function as usize])
    }
}

impl Numbers {
    fn new(imported: u32, order: &[usize]) -> Self {
        let mut numbers: Vec<u32> = (0..imported + order.len() as u32).collect();
        for (new, old) in (imported..).zip(order) {
            numbers[imported as usize + old] = new;
        }
        Self(numbers)
    }
}

/// The same program with its functions in a better order, and without notes for other tools.
pub fn sort(program: &[u8]) -> Result<Vec<u8>, Trouble> {
    let functions = Functions::read(program)?;
    let order = order(&functions);
    let mut numbers = Numbers::new(functions.imported, &order);
    let mut sorted = Module::new();
    for part in Parser::new(0).parse_all(program) {
        match part? {
            Payload::FunctionSection(_) => {
                let mut kinds = FunctionSection::new();
                for &function in &order {
                    kinds.function(functions.kinds[function]);
                }
                sorted.section(&kinds);
            }
            Payload::CodeSectionStart { .. } => {
                let mut code = CodeSection::new();
                for &function in &order {
                    let body = functions.bodies[function].clone();
                    utils::parse_function_body(&mut numbers, &mut code, body)?;
                }
                sorted.section(&code);
            }
            Payload::GlobalSection(old) => {
                let mut globals = GlobalSection::new();
                utils::parse_global_section(&mut numbers, &mut globals, old)?;
                sorted.section(&globals);
            }
            Payload::ExportSection(old) => {
                let mut exports = ExportSection::new();
                utils::parse_export_section(&mut numbers, &mut exports, old)?;
                sorted.section(&exports);
            }
            Payload::ElementSection(old) => {
                let mut elements = ElementSection::new();
                utils::parse_element_section(&mut numbers, &mut elements, old)?;
                sorted.section(&elements);
            }
            Payload::StartSection { func, .. } => {
                let function_index = numbers.function_index(func)?;
                sorted.section(&StartSection { function_index });
            }
            Payload::CustomSection(_) => {}
            // Everything else knows no functions.
            part => {
                if let Some((id, place)) = part.as_section() {
                    let data = &program[place];
                    sorted.section(&RawSection { id, data });
                }
            }
        }
    }
    Ok(sorted.finish())
}

#[cfg(test)]
mod tests {
    use wasm_encoder::{
        ConstExpr, DataSection, Elements, EntityType, ExportKind, Function, ImportSection,
        Instruction, MemorySection, MemoryType, RefType, TableSection, TableType, TypeSection,
        ValType,
    };
    use wasmparser::{ElementItems, Operator};

    use super::*;

    /// Two functions of the browser (0 and 1), four that are alike in pairs (2 to 5), and one that calls
    /// these (6). Two of them stand in the table.
    fn program() -> Vec<u8> {
        use Instruction::*;

        let long = |browser, last| {
            let hundreds = [I32Const(100_000), I32Const(200_000), I32Add];
            let first = [Call(browser)].into_iter().chain(hundreds);
            first.chain([I32Const(300_000), last]).collect()
        };
        let tens = |last| vec![I32Const(10), I32Const(20), last];
        let all = [2, 3, 4, 5].map(Call).into_iter();
        let own: [(u32, Vec<Instruction<'_>>); 5] = [
            (1, long(0, I32Mul)),
            (1, tens(I32Sub)),
            (1, long(1, I32DivS)),
            (1, tens(I32DivU)),
            (0, all.chain([I32Add, I32Add, I32Add, Drop]).collect()),
        ];

        let mut kinds = TypeSection::new();
        kinds.ty().function([], []);
        kinds.ty().function([], [ValType::I32]);
        let mut imports = ImportSection::new();
        imports.import("a", "a", EntityType::Function(0));
        imports.import("a", "b", EntityType::Function(0));
        let (mut functions, mut code) = (FunctionSection::new(), CodeSection::new());
        for (kind, steps) in &own {
            functions.function(*kind);
            let mut body = Function::new([]);
            for step in steps.iter().chain([&End]) {
                body.instruction(step);
            }
            code.function(&body);
        }
        let mut tables = TableSection::new();
        tables.table(TableType {
            element_type: RefType::FUNCREF,
            table64: false,
            minimum: 2,
            maximum: None,
            shared: false,
        });
        let mut memories = MemorySection::new();
        memories.memory(MemoryType {
            minimum: 1,
            maximum: None,
            memory64: false,
            shared: false,
            page_size_log2: None,
        });
        let mut exports = ExportSection::new();
        for (name, function) in [("all", 6), ("long", 2), ("tens again", 5)] {
            exports.export(name, ExportKind::Func, function);
        }
        let mut elements = ElementSection::new();
        let inside = Elements::Functions([3, 4][..].into());
        elements.active(None, &ConstExpr::i32_const(0), inside);
        let mut data = DataSection::new();
        data.active(0, &ConstExpr::i32_const(8), *b"stays");

        let mut program = Module::new();
        program
            .section(&kinds)
            .section(&imports)
            .section(&functions)
            .section(&tables)
            .section(&memories)
            .section(&exports)
            .section(&StartSection { function_index: 6 })
            .section(&elements)
            .section(&code)
            .section(&data);
        program.finish()
    }

    /// What a function does, with everything that it calls.
    fn does(functions: &Functions<'_>, number: u32) -> String {
        let Some(own) = number.checked_sub(functions.imported) else {
            return format!("browser {number}");
        };
        let steps = functions.bodies[own as usize].get_operators_reader();
        let steps = steps.expect("steps").into_iter().map(|step| match step {
            Ok(Operator::Call { function_index }) => does(functions, function_index),
            step => format!("{:?}", step.expect("a step")),
        });
        steps.collect::<Vec<_>>().join(", ")
    }

    /// Everything about a program that can be told from outside.
    fn outside(program: &[u8]) -> Vec<String> {
        let functions = Functions::read(program).expect("functions");
        let mut outside = Vec::new();
        for part in Parser::new(0).parse_all(program) {
            match part.expect("a part") {
                Payload::ExportSection(exports) => outside.extend(exports.into_iter().map(|one| {
                    let one = one.expect("an export");
                    format!("{}: {}", one.name, does(&functions, one.index))
                })),
                Payload::ElementSection(elements) => {
                    for part in elements {
                        let ElementItems::Functions(inside) = part.expect("a part").items else {
                            panic!("no functions");
                        };
                        let inside = inside.into_iter().map(|one| one.expect("a function"));
                        outside.extend(inside.map(|one| does(&functions, one)));
                    }
                }
                Payload::StartSection { func, .. } => outside.push(does(&functions, func)),
                Payload::DataSection(data) => outside.push(format!("{:?}", data.range().len())),
                _ => {}
            }
        }
        outside
    }

    #[test]
    fn functions_that_are_alike_come_together() {
        let program = program();
        let functions = Functions::read(&program).expect("functions");
        assert_eq!(functions.imported, 2);
        // The one that returns nothing, the two with the tens, and the two with the hundred thousands.
        assert_eq!(order(&functions), [4, 3, 1, 0, 2]);
    }

    #[test]
    fn the_program_does_the_same_as_before() {
        let program = program();
        let sorted = sort(&program).expect("a program");
        assert_ne!(sorted, program);
        assert_eq!(outside(&sorted), outside(&program));
        assert_eq!(outside(&sorted).len(), 7);
        wasmparser::validate(&sorted).expect("a browser takes it");
    }

    #[test]
    fn what_two_functions_have_in_common() {
        let [one, other] = [&b"abcdefgh"[..], &b"xbcdefgx"[..]].map(pieces);
        assert_eq!((one.len(), other.len()), (5, 5));
        assert_eq!(common(&one, &other), 3);
        assert_eq!(common(&one, &one), 5);
        assert_eq!(common(&one, &pieces(b"abc")), 0);
    }
}
