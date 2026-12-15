fn enrich_app_extension_fields(object: &mut JsonMap<String, JsonValue>) {
    let Some(app_extensions) = object.get("16").and_then(JsonValue::as_object).cloned() else {
        return;
    };

    if let Some(reaction_to) = app_extensions.get("reaction_to").and_then(JsonValue::as_str) {
        object.insert("is_reaction".to_string(), JsonValue::Bool(true));
        object.insert("reaction_to".to_string(), JsonValue::String(reaction_to.to_string()));
        if let Some(emoji) = app_extensions.get("emoji").and_then(JsonValue::as_str) {
            object.insert("reaction_emoji".to_string(), JsonValue::String(emoji.to_string()));
        }
        if let Some(sender) = app_extensions.get("sender").and_then(JsonValue::as_str) {
            object.insert("reaction_sender".to_string(), JsonValue::String(sender.to_string()));
        }
    }

    if let Some(reply_to) = app_extensions.get("reply_to").and_then(JsonValue::as_str) {
        object.insert("reply_to".to_string(), JsonValue::String(reply_to.to_string()));
    }
}

