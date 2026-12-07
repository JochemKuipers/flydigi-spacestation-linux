"""Recover .proto sources from protobuf-es descriptors embedded in Space Station's main.js.

Read-only against the vendor extract. Usage: extract_protos.py <main.js> <outdir>
"""
import base64, re, sys, pathlib
from google.protobuf import descriptor_pb2 as d

T = d.FieldDescriptorProto
SCALAR = {T.TYPE_DOUBLE: "double", T.TYPE_FLOAT: "float", T.TYPE_INT64: "int64", T.TYPE_UINT64: "uint64",
          T.TYPE_INT32: "int32", T.TYPE_FIXED64: "fixed64", T.TYPE_FIXED32: "fixed32", T.TYPE_BOOL: "bool",
          T.TYPE_STRING: "string", T.TYPE_BYTES: "bytes", T.TYPE_UINT32: "uint32", T.TYPE_SFIXED32: "sfixed32",
          T.TYPE_SFIXED64: "sfixed64", T.TYPE_SINT32: "sint32", T.TYPE_SINT64: "sint64"}


def short(name, pkg):
    name = name.lstrip(".")
    return name[len(pkg) + 1:] if pkg and name.startswith(pkg + ".") else name


def field(f, pkg, msg):
    if f.type in SCALAR:
        t = SCALAR[f.type]
    else:
        t = short(f.type_name, pkg)
    label = "repeated " if f.label == T.LABEL_REPEATED else ("optional " if f.proto3_optional else "")
    # map fields: nested *Entry message with map_entry option
    if f.label == T.LABEL_REPEATED and f.type == T.TYPE_MESSAGE:
        for n in msg.nested_type:
            if n.options.map_entry and f.type_name.endswith("." + msg.name + "." + n.name):
                k, v = n.field[0], n.field[1]
                kt = SCALAR.get(k.type, short(k.type_name, pkg))
                vt = SCALAR.get(v.type, short(v.type_name, pkg))
                return f"map<{kt}, {vt}> {f.name} = {f.number};"
    return f"{label}{t} {f.name} = {f.number};"


def enum(e, ind):
    out = [f"{ind}enum {e.name} {{"]
    if len({v.number for v in e.value}) != len(e.value):
        out.append(f"{ind}  option allow_alias = true;")
    out += [f"{ind}  {v.name} = {v.number};" for v in e.value]
    return out + [f"{ind}}}"]


def message(m, pkg, ind=""):
    out = [f"{ind}message {m.name} {{"]
    for e in m.enum_type:
        out += enum(e, ind + "  ")
    for n in m.nested_type:
        if not n.options.map_entry:
            out += message(n, pkg, ind + "  ")
    oneofs = {i: [] for i, o in enumerate(m.oneof_decl)}
    for f in m.field:
        if f.HasField("oneof_index") and not f.proto3_optional:
            oneofs[f.oneof_index].append(f)
        else:
            out.append(f"{ind}  {field(f, pkg, m)}")
    for i, fs in oneofs.items():
        if fs:
            out.append(f"{ind}  oneof {m.oneof_decl[i].name} {{")
            out += [f"{ind}    {field(f, pkg, m)}" for f in fs]
            out.append(f"{ind}  }}")
    return out + [f"{ind}}}"]


src = pathlib.Path(sys.argv[1]).read_text(errors="replace")
out = pathlib.Path(sys.argv[2]); out.mkdir(parents=True, exist_ok=True)
seen = {}
for b64 in re.findall(r'"(C[A-Za-z0-9+/]{200,}={0,2})"', src):
    try:
        raw = base64.b64decode(b64 + "=" * (-len(b64) % 4))
        fd = d.FileDescriptorProto(); fd.ParseFromString(raw)
    except Exception:
        continue
    if not fd.name.endswith(".proto") or fd.name in seen:
        continue
    seen[fd.name] = fd
    lines = ['syntax = "proto3";', f"package {fd.package};", ""]
    for e in fd.enum_type:
        lines += enum(e, "") + [""]
    for m in fd.message_type:
        lines += message(m, fd.package) + [""]
    (out / fd.name).write_text("\n".join(lines))
    print(f"{fd.name}: {len(fd.message_type)} messages, {len(fd.enum_type)} enums, {len(raw)} bytes")
