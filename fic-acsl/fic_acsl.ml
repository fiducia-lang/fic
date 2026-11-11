(* fic-acsl: every function's ACSL contract as one JSON object on stdout.

   Frama-C parses and types ACSL; this plugin serialises the result — the
   [Cil_types] logic AST of each function's specification — so that fic can
   read Frama-C's parsed object instead of re-parsing re-printed text. It
   decides nothing: every node is written under its [Cil_types] constructor
   name with its fields, and a node fic does not model is still written,
   with its pretty-printed text, so fic can name it in a diagnostic.

   Only user-written annotations are exported ([Emitter.end_user]): a
   specification Frama-C generated for a prototype is the verifier's, not
   the model's.

   Shape:

     {"functions": [
       {"name": "tally", "params": ["r"],
        "behaviors": [
          {"name": "default!",
           "requires": [{"text": "0 <= r < 5", "pred": <pred>}],
           "ensures":  [{"kind": "Normal", "text": "...", "pred": <pred>}],
           "assigns":  "any" | [{"text": "...", "term": <term>}]}],
        "defined": true, "file": "/abs/path/pingpong.c"}]}

   "defined" is true when the function's body is in this file (after
   preprocessing) and false when the file only declares it. "file" is the
   file that holds the declaration. `fire verify` reads both to find
   contracts on functions whose body it never sees.

   <pred> and <term> are objects with a "node" field first:
     {"node": "Prel", "rel": "Rle", "lhs": <term>, "rhs": <term>}
     {"node": "TBinOp", "op": "PlusA", "lhs": <term>, "rhs": <term>}
     {"node": "TLval", "host": {"kind": "TVar", "name": "r"}, "offset": []}
     {"node": "TLval", "host": {"kind": "TResult"},
      "offset": [{"kind": "TField", "name": "origin"}]}
     {"node": "Tat", "label": "Old", "term": <term>}
     {"node": "Tif", "cond": <pred>, "then": <term>, "else": <term>}   (Frama-C 33)
     {"node": "TConst", "const": {"kind": "Integer", "value": "5"}}
     {"node": "<other>", "text": "<pretty-printed>"}
*)

open Cil_types

module Self = Plugin.Register (struct
  (* Frama-C 33 requires the name to start with an uppercase letter. *)
  let name = "Fic-ACSL"
  let shortname = "fic-acsl"
  let help = "each function's ACSL contract as a JSON object on stdout, for fic"
end)

module Json = Self.False (struct
  let option_name = "-fic-acsl-json"
  let help = "print every function contract as one JSON object on stdout, for fic"
end)

let str s = `String s
let node name fields = `Assoc (("node", `String name) :: fields)
let pretty pp x = Format.asprintf "%a" pp x

(* The constructor name of a debug-printed node: "TSizeOf(...)" -> "TSizeOf". *)
let constructor printed =
  match String.index_opt printed '(' with
  | Some i -> String.sub printed 0 i
  | None -> String.trim printed

let label = function
  | BuiltinLabel Here -> "Here"
  | BuiltinLabel Old -> "Old"
  | BuiltinLabel Pre -> "Pre"
  | BuiltinLabel Post -> "Post"
  | BuiltinLabel LoopEntry -> "LoopEntry"
  | BuiltinLabel LoopCurrent -> "LoopCurrent"
  | BuiltinLabel Init -> "Init"
  | StmtLabel _ -> "Stmt"
  | FormalLabel s -> s

let relation = function
  | Rlt -> "Rlt"
  | Rgt -> "Rgt"
  | Rle -> "Rle"
  | Rge -> "Rge"
  | Req -> "Req"
  | Rneq -> "Rneq"

let binop = function
  | PlusA -> "PlusA"
  | PlusPI -> "PlusPI"
  | MinusA -> "MinusA"
  | MinusPI -> "MinusPI"
  | MinusPP -> "MinusPP"
  | Mult -> "Mult"
  | Div -> "Div"
  | Mod -> "Mod"
  | Shiftlt -> "Shiftlt"
  | Shiftrt -> "Shiftrt"
  | Lt -> "Lt"
  | Gt -> "Gt"
  | Le -> "Le"
  | Ge -> "Ge"
  | Eq -> "Eq"
  | Ne -> "Ne"
  | BAnd -> "BAnd"
  | BXor -> "BXor"
  | BOr -> "BOr"
  | LAnd -> "LAnd"
  | LOr -> "LOr"

let unop = function Neg -> "Neg" | BNot -> "BNot" | LNot -> "LNot"

let termination = function
  | Normal -> "Normal"
  | Exits -> "Exits"
  | Breaks -> "Breaks"
  | Continues -> "Continues"
  | Returns -> "Returns"

let constant = function
  | Integer (i, _) -> `Assoc [ ("kind", str "Integer"); ("value", str (Z.to_string i)) ]
  | Boolean b -> `Assoc [ ("kind", str "Boolean"); ("value", `Bool b) ]
  | LChr c -> `Assoc [ ("kind", str "LChr"); ("value", str (String.make 1 c)) ]
  | LEnum e -> `Assoc [ ("kind", str "LEnum"); ("name", str e.einame) ]
  | LStr _ -> `Assoc [ ("kind", str "LStr") ]
  | LWStr _ -> `Assoc [ ("kind", str "LWStr") ]
  | LReal _ -> `Assoc [ ("kind", str "LReal") ]

let rec term t =
  match t.term_node with
  | TConst c -> node "TConst" [ ("const", constant c) ]
  | TLval (host, offset) ->
      node "TLval" [ ("host", lhost host); ("offset", `List (offsets offset)) ]
  | TUnOp (op, a) -> node "TUnOp" [ ("op", str (unop op)); ("term", term a) ]
  | TBinOp (op, a, b) ->
      node "TBinOp" [ ("op", str (binop op)); ("lhs", term a); ("rhs", term b) ]
  | Tif (c, a, b) -> node "Tif" [ ("cond", pred c); ("then", term a); ("else", term b) ]
  | Tat (a, l) -> node "Tat" [ ("label", str (label l)); ("term", term a) ]
  | TCast (implicit, _, a) -> node "TCast" [ ("implicit", `Bool implicit); ("term", term a) ]
  | other ->
      node
        (constructor (pretty Cil_types_debug.pp_term_node other))
        [ ("text", str (pretty Printer.pp_term t)) ]

and offsets = function
  | TNoOffset -> []
  | TField (f, rest) -> `Assoc [ ("kind", str "TField"); ("name", str f.fname) ] :: offsets rest
  | TModel (m, rest) -> `Assoc [ ("kind", str "TModel"); ("name", str m.mi_name) ] :: offsets rest
  | TIndex (i, rest) -> `Assoc [ ("kind", str "TIndex"); ("term", term i) ] :: offsets rest

and lhost = function
  | TVar v -> `Assoc [ ("kind", str "TVar"); ("name", str v.lv_name) ]
  | TResult _ -> `Assoc [ ("kind", str "TResult") ]
  | TMem a -> `Assoc [ ("kind", str "TMem"); ("term", term a) ]

and pred p =
  let two name a b = node name [ ("lhs", pred a); ("rhs", pred b) ] in
  match p.pred_content with
  | Ptrue -> node "Ptrue" []
  | Pfalse -> node "Pfalse" []
  | Prel (r, a, b) -> node "Prel" [ ("rel", str (relation r)); ("lhs", term a); ("rhs", term b) ]
  | Pand (a, b) -> two "Pand" a b
  | Por (a, b) -> two "Por" a b
  | Pxor (a, b) -> two "Pxor" a b
  | Pimplies (a, b) -> two "Pimplies" a b
  | Piff (a, b) -> two "Piff" a b
  | Pnot a -> node "Pnot" [ ("pred", pred a) ]
  | Pif (c, a, b) -> node "Pif" [ ("cond", pred c); ("then", pred a); ("else", pred b) ]
  | Pat (a, l) -> node "Pat" [ ("label", str (label l)); ("pred", pred a) ]
  | other ->
      node
        (constructor (pretty Cil_types_debug.pp_predicate_node other))
        [ ("text", str (pretty Printer.pp_predicate p)) ]

let clause ip =
  let p = ip.ip_content.tp_statement in
  [ ("text", str (pretty Printer.pp_predicate p)); ("pred", pred p) ]

let assigns = function
  | WritesAny -> str "any"
  | Writes froms ->
      `List
        (List.map
           (fun (it, _) ->
             `Assoc
               [ ("text", str (pretty Printer.pp_identified_term it)); ("term", term it.it_content) ])
           froms)

let behavior b =
  `Assoc
    [
      ("name", str b.b_name);
      ("requires", `List (List.map (fun ip -> `Assoc (clause ip)) b.b_requires));
      ( "ensures",
        `List
          (List.map
             (fun (kind, ip) -> `Assoc (("kind", str (termination kind)) :: clause ip))
             b.b_post_cond) );
      ("assigns", assigns b.b_assigns);
    ]

(* The user-written specification of [kf], if it has one. *)
let func kf =
  match Annotations.funspec ~emitter:Emitter.end_user kf with
  | exception Annotations.No_funspec _ -> None
  | spec when spec.spec_behavior = [] -> None
  | spec ->
      Some
        (`Assoc
          [
            ("name", str (Kernel_function.get_name kf));
            ( "params",
              `List (List.map (fun v -> str v.vname) (Kernel_function.get_formals kf)) );
            ("behaviors", `List (List.map behavior spec.spec_behavior));
            (* "defined": the body is in this translation unit. "file": the
               file with the declaration. Without a body, WP cannot prove the
               contract; it only uses it at calls. *)
            ("defined", `Bool (Kernel_function.is_definition kf));
            ( "file",
              str (Filepath.to_string_abs (Fileloc.path (Kernel_function.get_location kf))) );
          ])

let main () =
  if Json.get () then begin
    ignore (Ast.get ());
    let functions = ref [] in
    Globals.Functions.iter (fun kf ->
        match func kf with Some j -> functions := j :: !functions | None -> ());
    let json = `Assoc [ ("functions", `List (List.rev !functions)) ] in
    (* Level 0 so `-quiet` does not swallow it; plain, no `[fic-acsl]` prefix. *)
    Self.printf ~level:0 "%s" (Yojson.Safe.to_string json)
  end

let () = Boot.Main.extend main
