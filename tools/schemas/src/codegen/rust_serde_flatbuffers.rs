use crate::codegen::rust_common::format_ident;
use crate::json_schema::{CodegenHint, CodegenLanguage, FlatbuffersMapFormat};
use crate::model;
use crate::utils::indent_writer::IndentWriter;
use std::borrow::Cow;
use std::io::Write;

const PREAMBLE: &str = indoc::indoc!(
    r#"
    ////////////////////////////////////////////////////////////////////////////////////////////////////////////////////////
    // WARNING: This file is auto-generated from Open Data Fabric Schemas
    // See: http://opendatafabric.org/
    ////////////////////////////////////////////////////////////////////////////////////////////////////////////////////////

    #![allow(unused_variables)]
    #![allow(unused_mut)]
    #![allow(clippy::all)]
    #![allow(clippy::pedantic)]

    use super::proxies_generated as fb;
    use crate as odf;
    use std::convert::TryFrom;
    use std::path::PathBuf;

    use ::flatbuffers::{FlatBufferBuilder, Table, UnionWIPOffset, WIPOffset};
    use chrono::prelude::*;
    use setty::types::{ByteSize, DurationString};

    pub trait FlatbuffersSerializable<'fb> {
        type OffsetT;
        fn serialize(&self, fb: &mut FlatBufferBuilder<'fb>) -> Self::OffsetT;
    }

    pub trait FlatbuffersDeserializable<T> {
        fn deserialize(fb: T) -> Self;
    }

    pub trait FlatbuffersEnumSerializable<'fb, E> {
        fn serialize(&self, fb: &mut FlatBufferBuilder<'fb>) -> (E, WIPOffset<UnionWIPOffset>);
    }

    pub trait FlatbuffersEnumDeserializable<'fb, E> {
        fn deserialize(table: Table<'fb>, t: E) -> Self
        where
            Self: Sized;
    }
    "#
);

const FOOTER: &str = indoc::indoc!(
    r#"
    ////////////////////////////////////////////////////////////////////////////////////////////////////////////////////////
    // Helpers
    ////////////////////////////////////////////////////////////////////////////////////////////////////////////////////////

    pub(crate) fn datetime_to_fb(dt: &DateTime<Utc>) -> fb::Timestamp {
        fb::Timestamp::new(
            dt.year(),
            dt.ordinal() as u16,
            dt.naive_utc().num_seconds_from_midnight(),
            dt.naive_utc().nanosecond(),
        )
    }

    pub(crate) fn fb_to_datetime(dt: &fb::Timestamp) -> DateTime<Utc> {
        let naive_date_time = NaiveDate::from_yo_opt(dt.year(), dt.ordinal() as u32)
            .unwrap()
            .and_time(
                NaiveTime::from_num_seconds_from_midnight_opt(
                    dt.seconds_from_midnight(),
                    dt.nanoseconds(),
                )
                .unwrap(),
            );
        Utc.from_local_datetime(&naive_date_time).unwrap()
    }

    pub(crate) fn duration_to_fb(v: &DurationString) -> fb::Duration {
        fb::Duration::new(v.as_nanos() as u64)
    }

    pub(crate) fn fb_to_duration(v: &fb::Duration) -> DurationString {
        DurationString::new(std::time::Duration::from_nanos(v.nanoseconds()))
    }
    "#
);

////////////////////////////////////////////////////////////////////////////////////////////////////////////////////////

struct Helpers {
    model: model::Model,
}

impl Helpers {
    fn is_union(&self, typ: &model::Type) -> bool {
        match typ {
            model::Type::Custom(id) => {
                let typ = self.model.types.get(id).unwrap();
                match typ {
                    model::TypeDefinition::Union(_) => true,
                    _ => false,
                }
            }
            _ => false,
        }
    }

    fn is_enum(&self, typ: &model::Type) -> bool {
        match typ {
            model::Type::Custom(id) => {
                let typ = self.model.types.get(id).unwrap();
                match typ {
                    model::TypeDefinition::Enum(_) => true,
                    _ => false,
                }
            }
            _ => false,
        }
    }

    fn is_enum_id(&self, id: &model::TypeId) -> bool {
        match self.model.types.get(id).unwrap() {
            model::TypeDefinition::Enum(_) => true,
            _ => false,
        }
    }

    fn is_integer(&self, typ: &model::Type) -> bool {
        match typ {
            model::Type::Int8
            | model::Type::Int16
            | model::Type::Int32
            | model::Type::Int64
            | model::Type::UInt8
            | model::Type::UInt16
            | model::Type::UInt32
            | model::Type::UInt64
            | model::Type::ByteSize => true,
            model::Type::Null
            | model::Type::Boolean
            | model::Type::String
            | model::Type::DatasetAlias
            | model::Type::DatasetDid
            | model::Type::DatasetRef
            | model::Type::AccountDid
            | model::Type::AccountName
            | model::Type::NodeDid
            | model::Type::ResourceId
            | model::Type::ResourceName
            | model::Type::TypeUri
            | model::Type::TypeName
            | model::Type::TypeRef
            | model::Type::DateTime
            | model::Type::Duration
            | model::Type::Flatbuffers
            | model::Type::Multicodec
            | model::Type::Multihash
            | model::Type::Path
            | model::Type::Regex
            | model::Type::Url
            | model::Type::Did
            | model::Type::Generic(_)
            | model::Type::Array(_)
            | model::Type::Custom(_)
            | model::Type::AnyJson => false,
        }
    }

    fn is_boolean(&self, typ: &model::Type) -> bool {
        match typ {
            model::Type::Boolean => true,
            _ => false,
        }
    }
}

////////////////////////////////////////////////////////////////////////////////////////////////////////////////////////

pub fn render(model: model::Model, w: &mut dyn std::io::Write) -> Result<(), std::io::Error> {
    let mut w = IndentWriter::new(w, "  ");
    render_impl(model, &mut w)
}

fn render_impl(
    model: model::Model,
    w: &mut IndentWriter<&mut dyn std::io::Write>,
) -> Result<(), std::io::Error> {
    writeln!(w, "{}", PREAMBLE)?;

    let helpers = Helpers {
        model: model.clone(),
    };

    for typ in model.types.values() {
        if typ.id().parent().is_none()
            && matches!(
                typ.id().name(),
                "Manifest" | "DatasetSnapshot" | "Resource" | "ResourceInput"
            )
        {
            continue;
        }

        // We don't yet serialize resources to flatbuffers
        if matches!(typ.metatype(), model::MetaType::Resource) {
            continue;
        }

        // Actions carry no data and are never serialized
        if matches!(typ.metatype(), model::MetaType::Action) {
            continue;
        }

        if typ
            .get_hint::<String>(CodegenLanguage::Rust, CodegenHint::DtoType)
            .is_some()
        {
            // Externally defined types should implement their own
            // flatbuffer serialization using proxy types generated from ODF schemas
            continue;
        }

        if matches!(typ, model::TypeDefinition::Scalar(_)) {
            // TODO: Not supporting top-level scalar types yet
            continue;
        }

        writeln!(
            w,
            "////////////////////////////////////////////////////////////////////////////////////////////////////////////////////////"
        )?;
        writeln!(w, "// {}", typ.id().join(""))?;
        writeln!(w, "// Schema: {}", typ.id().schema_id())?;
        writeln!(
            w,
            "////////////////////////////////////////////////////////////////////////////////////////////////////////////////////////"
        )?;
        writeln!(w, "")?;

        match &typ {
            model::TypeDefinition::Struct(t) => render_struct(t, &helpers, w)?,
            model::TypeDefinition::Union(t) => render_union(t, w)?,
            model::TypeDefinition::Enum(t) => render_enum(t, w)?,
            model::TypeDefinition::Map(t) => render_map(t, w)?,
            model::TypeDefinition::Scalar(_) => unreachable!(),
        }
        writeln!(w)?;
    }

    writeln!(w, "{}", FOOTER)?;
    Ok(())
}

////////////////////////////////////////////////////////////////////////////////////////////////////////////////////////

fn render_struct(
    typ: &model::Struct,
    helpers: &Helpers,
    w: &mut IndentWriter<&mut dyn std::io::Write>,
) -> Result<(), std::io::Error> {
    let context = typ.id.context();
    let name = typ.id.join("");

    writeln!(
        w,
        "impl<'fb> FlatbuffersSerializable<'fb> for odf::{context}::{name} {{"
    )?;
    writeln!(w, "type OffsetT = WIPOffset<fb::{name}<'fb>>;")?;
    writeln!(w)?;
    writeln!(
        w,
        "fn serialize(&self, fb: &mut FlatBufferBuilder <'fb>) -> Self::OffsetT {{"
    )?;

    let mut preserialized = Vec::new();
    for field in typ.fields.values() {
        let preser = render_field_pre_ser(field, helpers, w)?;
        preserialized.push(preser);
    }

    writeln!(w, "let mut builder = fb::{name}Builder::new(fb);")?;

    for (field, preserialized) in typ.fields.values().zip(preserialized) {
        render_field_ser(field, preserialized, helpers, w)?;
    }

    writeln!(w, "builder.finish()")?;
    writeln!(w, "}}")?;
    writeln!(w, "}}")?;
    writeln!(w)?;

    writeln!(
        w,
        "impl<'fb> FlatbuffersDeserializable<fb::{name}<'fb>> for odf::{context}::{name} {{"
    )?;
    writeln!(w, "fn deserialize(proxy: fb::{name}<'fb>) -> Self {{")?;
    writeln!(w, "odf::{context}::{name} {{")?;

    for field in typ.fields.values() {
        render_field_de(field, helpers, w)?;
    }

    writeln!(w, "}}")?;
    writeln!(w, "}}")?;
    writeln!(w, "}}")?;
    Ok(())
}

////////////////////////////////////////////////////////////////////////////////////////////////////////////////////////
// Pre serialization
////////////////////////////////////////////////////////////////////////////////////////////////////////////////////////

fn render_field_pre_ser(
    field: &model::Field,
    helpers: &Helpers,
    w: &mut IndentWriter<&mut dyn std::io::Write>,
) -> Result<bool, std::io::Error> {
    let name = format_ident(&field.name);

    if field.optional {
        let mut buf = Vec::<u8>::new();
        format_pre_ser_type(format!("v"), &field.typ, helpers, &mut buf)?;
        if !buf.is_empty() {
            writeln!(w, "let {name}_offset = self.{name}.as_ref().map(|v| {{")?;
            w.write_all(&buf)?;
            writeln!(w, "}});")?;
            Ok(true)
        } else {
            Ok(false)
        }
    } else {
        let mut buf = Vec::<u8>::new();
        format_pre_ser_type(
            format!("self.{}", format_ident(&field.name)),
            &field.typ,
            helpers,
            &mut buf,
        )?;
        if !buf.is_empty() {
            writeln!(w, "let {name}_offset = {{")?;
            w.write_all(&buf)?;
            writeln!(w, "}};")?;
            Ok(true)
        } else {
            Ok(false)
        }
    }
}

fn format_pre_ser_type(
    name: String,
    typ: &model::Type,
    helpers: &Helpers,
    w: &mut dyn std::io::Write,
) -> Result<(), std::io::Error> {
    let name = format_ident(&name);

    match typ {
        model::Type::Null => unreachable!(),
        model::Type::Boolean
        | model::Type::Int8
        | model::Type::Int16
        | model::Type::Int32
        | model::Type::Int64
        | model::Type::UInt8
        | model::Type::UInt16
        | model::Type::UInt32
        | model::Type::UInt64
        | model::Type::ByteSize
        | model::Type::DateTime
        | model::Type::Duration => (),
        model::Type::String => writeln!(w, "fb.create_string(&{name})")?,
        model::Type::AccountName
        | model::Type::ResourceName
        | model::Type::TypeUri
        | model::Type::TypeName
        | model::Type::TypeRef
        | model::Type::DatasetAlias
        | model::Type::DatasetRef => writeln!(w, "fb.create_string(&{name}.to_string())")?,
        model::Type::Did
        | model::Type::AccountDid
        | model::Type::DatasetDid
        | model::Type::NodeDid
        | model::Type::ResourceId => writeln!(w, "fb.create_vector(&{name}.as_bytes())")?,
        model::Type::Flatbuffers | model::Type::Generic(_) => {
            writeln!(w, "fb.create_vector(&{name}[..])")?
        }
        model::Type::Multicodec => todo!(),
        model::Type::Multihash => writeln!(w, "fb.create_vector(&{name}.as_bytes().as_slice())")?,
        model::Type::Path => writeln!(w, "fb.create_string({name}.to_str().unwrap())")?,
        model::Type::Regex | model::Type::Url => writeln!(w, "fb.create_string(&{name})")?,
        model::Type::Array(array) => {
            writeln!(w, "let offsets: Vec<_> = {name}.iter().map(|i| {{")?;
            if helpers.is_union(&array.item_type) {
                let model::Type::Custom(type_id) = array.item_type.as_ref() else {
                    unreachable!()
                };
                writeln!(w, "let (value_type, value_offset) = i.serialize(fb);")?;
                writeln!(
                    w,
                    "let mut builder = fb::{}WrapperBuilder::new(fb);",
                    type_id.join("")
                )?;
                writeln!(w, "builder.add_value_type(value_type);")?;
                writeln!(w, "builder.add_value(value_offset);")?;
                writeln!(w, "builder.finish()")?;
            } else {
                let mut buf = Vec::<u8>::new();
                format_pre_ser_type(format!("i"), &array.item_type, helpers, &mut buf)?;

                if !buf.is_empty() {
                    w.write_all(&buf)?;
                } else {
                    render_type_ser(format!("i"), &array.item_type, helpers, w)?;
                }
            }
            writeln!(w, "}}).collect();")?;
            writeln!(w, "fb.create_vector(&offsets)")?;
        }
        model::Type::Custom(id) if helpers.is_enum_id(id) => (),
        model::Type::Custom(_) => writeln!(w, "{name}.serialize(fb)")?,
        model::Type::AnyJson => writeln!(
            w,
            "fb.create_string(&serde_json::to_string(&{name}).unwrap())"
        )?,
    }
    Ok(())
}

////////////////////////////////////////////////////////////////////////////////////////////////////////////////////////
// Serialization
////////////////////////////////////////////////////////////////////////////////////////////////////////////////////////

fn render_field_ser(
    field: &model::Field,
    preserialized: bool,
    helpers: &Helpers,
    w: &mut IndentWriter<&mut dyn std::io::Write>,
) -> Result<(), std::io::Error> {
    let ident = format_ident(&field.name);
    let name = ident.trim_start_matches("r#");
    let accessor = format_accessor(&field.name);

    if preserialized {
        if !field.optional {
            if helpers.is_union(&field.typ) {
                writeln!(w, "builder.add_{name}_type({name}_offset.0);")?;
                writeln!(w, "builder.add_{accessor}({name}_offset.1);")?;
            } else {
                writeln!(w, "builder.add_{accessor}({name}_offset);")?;
            }
        } else {
            if helpers.is_union(&field.typ) {
                writeln!(
                    w,
                    "{name}_offset.map(|(e, off)| {{ builder.add_{name}_type(e); builder.add_{accessor}(off) }});"
                )?;
            } else {
                writeln!(w, "{name}_offset.map(|off| builder.add_{accessor}(off));")?;
            }
        }
    } else {
        if !field.optional {
            writeln!(w, "builder.add_{name}(")?;
            render_type_ser(format!("self.{name}"), &field.typ, helpers, w)?;
            writeln!(w, ");")?;
        } else {
            writeln!(w, "self.{name}.map(|v| builder.add_{accessor}(")?;
            render_type_ser(format!("v"), &field.typ, helpers, w)?;
            writeln!(w, "));")?;
        }
    }
    Ok(())
}

fn render_type_ser(
    name: String,
    typ: &model::Type,
    helpers: &Helpers,
    w: &mut dyn std::io::Write,
) -> Result<(), std::io::Error> {
    match typ {
        model::Type::Null => unreachable!(),
        model::Type::Boolean
        | model::Type::Int8
        | model::Type::Int16
        | model::Type::Int32
        | model::Type::Int64
        | model::Type::UInt8
        | model::Type::UInt16
        | model::Type::UInt32
        | model::Type::UInt64 => writeln!(w, "{name}")?,
        model::Type::ByteSize => writeln!(w, "{name}.as_u64()")?,
        model::Type::String
        | model::Type::Did
        | model::Type::DatasetAlias
        | model::Type::DatasetDid
        | model::Type::DatasetRef
        | model::Type::Flatbuffers
        | model::Type::Multicodec
        | model::Type::Multihash
        | model::Type::Path
        | model::Type::Regex
        | model::Type::Url
        | model::Type::AccountDid
        | model::Type::AccountName
        | model::Type::NodeDid
        | model::Type::ResourceId
        | model::Type::ResourceName
        | model::Type::TypeUri
        | model::Type::TypeName
        | model::Type::TypeRef
        | model::Type::Generic(_)
        | model::Type::Array(_) => (),
        model::Type::DateTime => writeln!(w, "&datetime_to_fb(&{name})")?,
        model::Type::Duration => writeln!(w, "&duration_to_fb(&{name})")?,
        model::Type::Custom(type_id) if helpers.is_enum_id(type_id) => {
            writeln!(w, "{name}.into()")?
        }
        model::Type::Custom(_) => (),
        model::Type::AnyJson => (),
    }
    Ok(())
}

////////////////////////////////////////////////////////////////////////////////////////////////////////////////////////
// Deserialization
////////////////////////////////////////////////////////////////////////////////////////////////////////////////////////

fn render_field_de(
    field: &model::Field,
    helpers: &Helpers,
    w: &mut IndentWriter<&mut dyn std::io::Write>,
) -> Result<(), std::io::Error> {
    let name = format_ident(&field.name);
    let accessor = format_accessor(&field.name);

    let container = field.get_hint::<String>(CodegenLanguage::Rust, CodegenHint::Container);

    writeln!(w, "{name}:")?;
    if !field.optional
        && (helpers.is_enum(&field.typ)
            || helpers.is_integer(&field.typ)
            || helpers.is_boolean(&field.typ))
    {
        render_type_de(
            format!("proxy.{accessor}()"),
            &field.typ,
            format!("proxy.{name}_type()"),
            helpers,
            w,
        )?;
    } else {
        writeln!(w, "proxy.{accessor}().map(|v| {{")?;
        if let Some(container) = &container {
            writeln!(w, "{container}::new(")?;
        }
        render_type_de(
            format!("v"),
            &field.typ,
            format!("proxy.{name}_type()"),
            helpers,
            w,
        )?;
        if container.is_some() {
            writeln!(w, ")")?;
        }
        writeln!(w, "}})")?;
        if !field.optional {
            writeln!(w, ".unwrap()")?;
        }
    }
    writeln!(w, ",")?;
    Ok(())
}

fn render_type_de(
    name: String,
    typ: &model::Type,
    enum_t_accessor: String,
    helpers: &Helpers,
    w: &mut IndentWriter<&mut dyn std::io::Write>,
) -> Result<(), std::io::Error> {
    match typ {
        model::Type::Null => unreachable!(),
        model::Type::Boolean
        | model::Type::Int8
        | model::Type::Int16
        | model::Type::Int32
        | model::Type::Int64
        | model::Type::UInt8
        | model::Type::UInt16
        | model::Type::UInt32
        | model::Type::UInt64 => writeln!(w, "{name}")?,
        model::Type::ByteSize => writeln!(w, "ByteSize::from({name})")?,
        model::Type::String => writeln!(w, "{name}.to_owned()")?,
        model::Type::Did => writeln!(w, "odf::Did::from_bytes({name}.bytes()).unwrap()")?,
        model::Type::DatasetAlias => writeln!(
            w,
            "odf::datasets::legacy::DatasetAlias::try_from({name}).unwrap()"
        )?,
        model::Type::DatasetDid => writeln!(
            w,
            "odf::datasets::DatasetDid::from_bytes({name}.bytes()).unwrap()"
        )?,
        model::Type::DatasetRef => writeln!(
            w,
            "odf::datasets::legacy::DatasetRef::try_from({name}).unwrap()"
        )?,
        model::Type::DateTime => writeln!(w, "fb_to_datetime({name})")?,
        model::Type::Duration => writeln!(w, "fb_to_duration({name})")?,
        model::Type::Flatbuffers | model::Type::Generic(_) => {
            writeln!(w, "{name}.bytes().to_vec()")?
        }
        model::Type::Multicodec => todo!(),
        model::Type::Multihash => {
            writeln!(w, "odf::Multihash::from_bytes({name}.bytes()).unwrap()")?
        }
        model::Type::Path => writeln!(w, "PathBuf::from({name})")?,
        model::Type::Regex => writeln!(w, "{name}.to_owned()")?,
        model::Type::Url => writeln!(w, "{name}.to_owned()")?,
        model::Type::Array(array) => {
            writeln!(w, "{name}.iter().map(|i| ")?;
            if helpers.is_union(&array.item_type) {
                render_type_de(
                    format!("i.value().unwrap()"),
                    &array.item_type,
                    format!("i.value_type()"),
                    helpers,
                    w,
                )?;
            } else {
                render_type_de(format!("i"), &array.item_type, "".to_string(), helpers, w)?;
            }
            writeln!(w, ").collect()")?;
        }
        model::Type::Custom(type_id) => match helpers.model.types.get(type_id).unwrap() {
            model::TypeDefinition::Enum(_) => writeln!(w, "{name}.into()")?,
            model::TypeDefinition::Struct(_) | model::TypeDefinition::Map(_) => writeln!(
                w,
                "odf::{}::{}::deserialize({name})",
                type_id.context(),
                type_id.join("")
            )?,
            model::TypeDefinition::Union(_) => writeln!(
                w,
                "odf::{}::{}::deserialize({name}, {enum_t_accessor})",
                type_id.context(),
                type_id.join("")
            )?,
            model::TypeDefinition::Scalar(_) => unreachable!(),
        },
        model::Type::AnyJson => writeln!(w, "serde_json::from_str({name}).unwrap()")?,
        model::Type::AccountDid => writeln!(
            w,
            "odf::auth::AccountDid::from_bytes({name}.bytes()).unwrap()"
        )?,
        model::Type::AccountName => {
            writeln!(w, "odf::auth::AccountName::try_from({name}).unwrap()")?
        }
        model::Type::NodeDid => {
            writeln!(w, "odf::auth::NodeDid::from_bytes({name}.bytes()).unwrap()")?
        }
        model::Type::ResourceId => writeln!(
            w,
            "odf::resources::ResourceID::from_bytes({name}.bytes()).unwrap()"
        )?,
        model::Type::ResourceName => {
            writeln!(w, "odf::resources::ResourceName::try_from({name}).unwrap()")?
        }
        model::Type::TypeUri => writeln!(w, "odf::resources::TypeUri::try_from({name}).unwrap()")?,
        model::Type::TypeName => {
            writeln!(w, "odf::resources::TypeName::try_from({name}).unwrap()")?
        }
        model::Type::TypeRef => writeln!(w, "odf::resources::TypeRef::try_from({name}).unwrap()")?,
    }
    Ok(())
}

////////////////////////////////////////////////////////////////////////////////////////////////////////////////////////

fn render_union(
    typ: &model::Union,
    w: &mut IndentWriter<&mut dyn std::io::Write>,
) -> Result<(), std::io::Error> {
    let context = typ.id.context();
    let name = typ.id.join("");

    writeln!(
        w,
        "impl<'fb> FlatbuffersEnumSerializable<'fb, fb::{name}> for odf::{context}::{name} {{"
    )?;
    writeln!(
        w,
        "fn serialize(&self, fb: &mut FlatBufferBuilder<'fb>) -> (fb::{name}, WIPOffset<UnionWIPOffset>) {{"
    )?;
    writeln!(w, "match self {{")?;

    for variant in &typ.variants {
        let typ = variant.join("");
        let var = variant.name();
        writeln!(
            w,
            "odf::{context}::{name}::{var}(v) => (fb::{name}::{typ}, v.serialize(fb).as_union_value()),"
        )?;
    }

    writeln!(w, "}}")?;
    writeln!(w, "}}")?;
    writeln!(w, "}}")?;
    writeln!(w)?;
    writeln!(
        w,
        "impl<'fb> FlatbuffersEnumDeserializable<'fb, fb::{name}> for odf::{context}::{name} {{"
    )?;
    writeln!(
        w,
        "fn deserialize(table: flatbuffers::Table<'fb>, t: fb::{name}) -> Self {{"
    )?;
    writeln!(w, "match t {{")?;

    for variant in &typ.variants {
        let var_ctx = variant.context();
        let typ = variant.join("");
        let var = variant.name();
        writeln!(w, "fb::{name}::{typ} => odf::{context}::{name}::{var}(")?;
        writeln!(w, "    odf::{var_ctx}::{typ}::deserialize(")?;
        writeln!(w, "        unsafe {{ fb::{typ}::init_from_table(table) }}")?;
        writeln!(w, "    )")?;
        writeln!(w, "),")?;
    }
    writeln!(w, "_ => panic!(\"Invalid enum value: {{}}\", t.0),")?;

    writeln!(w, "}}")?;
    writeln!(w, "}}")?;
    writeln!(w, "}}")?;

    Ok(())
}

////////////////////////////////////////////////////////////////////////////////////////////////////////////////////////

fn render_enum(
    typ: &model::Enum,
    w: &mut IndentWriter<&mut dyn std::io::Write>,
) -> Result<(), std::io::Error> {
    let context = typ.id.context();
    let name = &typ.id.join("");

    writeln!(w, "impl From<odf::{context}::{name}> for fb::{name} {{")?;
    writeln!(w, "fn from(v: odf::{context}::{name}) -> Self {{")?;
    writeln!(w, "match v {{")?;
    for variant in &typ.variants {
        writeln!(
            w,
            "odf::{context}::{name}::{variant} => fb::{name}::{variant},"
        )?;
    }
    writeln!(w, "}}")?;
    writeln!(w, "}}")?;
    writeln!(w, "}}")?;
    writeln!(w, "")?;
    writeln!(w, "impl Into<odf::{context}::{name}> for fb::{name} {{")?;
    writeln!(w, "fn into(self) -> odf::{context}::{name} {{")?;
    writeln!(w, "match self {{")?;
    for variant in &typ.variants {
        writeln!(
            w,
            "fb::{name}::{variant} => odf::{context}::{name}::{variant},"
        )?;
    }
    writeln!(w, "_ => panic!(\"Invalid enum value: {{}}\", self.0),")?;
    writeln!(w, "}}")?;
    writeln!(w, "}}")?;
    writeln!(w, "}}")?;

    Ok(())
}

////////////////////////////////////////////////////////////////////////////////////////////////////////////////////////

fn render_map(typ: &model::Map, w: &mut dyn std::io::Write) -> Result<(), std::io::Error> {
    match typ.get_hint::<FlatbuffersMapFormat>(CodegenLanguage::Flatbuffers, CodegenHint::MapFormat)
    {
        None => render_map_with_entry_table(typ, w),
        Some(FlatbuffersMapFormat::JsonEncodedString) => render_map_json_encoded_string(typ, w),
    }
}

fn render_map_with_entry_table(
    typ: &model::Map,
    w: &mut dyn std::io::Write,
) -> Result<(), std::io::Error> {
    let context = typ.id.context();
    let name = typ.id.join("");

    let has_value_dto_type = typ
        .get_hint::<String>(CodegenLanguage::Rust, CodegenHint::MapValueDtoType)
        .is_some();

    let value_ser = match &typ.value_type {
        model::Type::AnyJson if has_value_dto_type => format!(
            "fb.create_string(&serde_json::to_string(&serde_json::Value::from(value.clone())).unwrap())"
        ),
        model::Type::AnyJson => format!("fb.create_string(&serde_json::to_string(value).unwrap())"),
        model::Type::Custom(_) => format!("value.serialize(fb)"),
        _ => unreachable!(),
    };
    let value_de = match &typ.value_type {
        model::Type::AnyJson if has_value_dto_type => format!(
            "serde_json::from_str::<serde_json::Value>(entry.value().unwrap()).unwrap().into()"
        ),
        model::Type::AnyJson => format!("serde_json::from_str(entry.value().unwrap()).unwrap()"),
        model::Type::Custom(id) => {
            format!(
                "odf::{}::{}::deserialize(entry.value().unwrap())",
                id.context(),
                id.join("")
            )
        }
        _ => unreachable!(),
    };

    writeln!(
        w,
        r#"
        impl<'fb> FlatbuffersSerializable<'fb> for odf::{context}::{name} {{
            type OffsetT = WIPOffset<fb::{name}<'fb>>;

            fn serialize(&self, fb: &mut FlatBufferBuilder<'fb>) -> Self::OffsetT {{
                let entries: Vec<_> = self
                    .entries
                    .iter()
                    .map(|(key, value)| {{
                        let key_offset = fb.create_string(key.as_str());
                        let value_offset = {value_ser};
                        let mut entry_builder = fb::{name}EntryBuilder::new(fb);
                        entry_builder.add_key(key_offset);
                        entry_builder.add_value(value_offset);
                        entry_builder.finish()
                    }})
                    .collect();
                let entries_offset = fb.create_vector(&entries);
                let mut builder = fb::{name}Builder::new(fb);
                builder.add_entries(entries_offset);
                builder.finish()
            }}
        }}

        impl<'fb> FlatbuffersDeserializable<fb::{name}<'fb>> for odf::{context}::{name} {{
            fn deserialize(proxy: fb::{name}<'fb>) -> Self {{
                Self {{
                    entries: proxy
                        .entries()
                        .unwrap_or_default()
                        .iter()
                        .map(|entry| {{
                            let key = entry.key().parse().unwrap();
                            let value = {value_de};
                            (key, value)
                        }})
                        .collect(),
                }}
            }}
        }}
        "#
    )?;
    Ok(())
}

fn render_map_json_encoded_string(
    typ: &model::Map,
    w: &mut dyn std::io::Write,
) -> Result<(), std::io::Error> {
    let context = typ.id.context();
    let name = typ.id.join("");

    writeln!(
        w,
        r#"
        impl<'fb> FlatbuffersSerializable<'fb> for odf::{context}::{name} {{
            type OffsetT = WIPOffset<fb::{name}<'fb>>;

            fn serialize(&self, fb: &mut FlatBufferBuilder<'fb>) -> Self::OffsetT {{
                let entries_offset = fb.create_string(&serde_json::to_string(&self.entries).unwrap());
                let mut builder = fb::{name}Builder::new(fb);
                builder.add_entries(entries_offset);
                builder.finish()
            }}
        }}

        impl<'fb> FlatbuffersDeserializable<fb::{name}<'fb>> for odf::{context}::{name} {{
            fn deserialize(proxy: fb::{name}<'fb>) -> Self {{
                let entries = serde_json::from_str(proxy.entries().unwrap()).unwrap();
                Self {{ entries }}
            }}
        }}
        "#
    )?;
    Ok(())
}

////////////////////////////////////////////////////////////////////////////////////////////////////////////////////////

fn format_accessor<'a>(ident: &'a str) -> Cow<'a, str> {
    match ident {
        "type" => "type_".into(),
        "ref" => "ref_".into(),
        _ => Cow::Borrowed(ident.trim_start_matches("$")),
    }
}

////////////////////////////////////////////////////////////////////////////////////////////////////////////////////////
