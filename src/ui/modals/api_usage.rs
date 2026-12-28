use iced::widget::{button, column, container, row, space, text};
use iced::{Alignment, Element, Length};
use serde_json::Value;

use crate::api::openapi;
use crate::domain::i18n::Language;
use crate::ui::icons;
use crate::ui::state::{NativeAppState, SettingsModalState, UiMessage};
use crate::ui::theme::{self, ChatworkPalette};

pub(super) fn view<'a>(
    state: &'a NativeAppState,
    settings: &'a SettingsModalState,
    palette: &ChatworkPalette,
    lang: Language,
) -> Element<'a, UiMessage> {
    let spec = openapi::reference();
    let copy = button(
        row![
            icons::icon(icons::copy(), 13.0, palette.accent_primary),
            text(label(
                lang,
                "Sao chép OpenAPI JSON",
                "Copy OpenAPI JSON",
                "OpenAPI JSON をコピー"
            ))
            .size(12),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .style(theme::secondary_button)
    .on_press(UiMessage::CopyOpenApiSpec);

    let mut body = column![row![
        text("OpenAPI 3.1").size(18).font(theme::font_semibold()),
        space::horizontal(),
        copy,
    ]
    .align_y(Alignment::Center)
    .spacing(6)
    .wrap(),]
    .spacing(10)
    .width(Length::Fill);

    if let Some(origin) = openapi::display_origin(&state.host_url) {
        body = body.push(
            text(origin)
                .font(theme::font_mono())
                .size(12)
                .color(palette.text_secondary),
        );
    }
    if state.config.ai.enabled {
        let ai = &state.config.ai;
        let provider = ai.provider.display_name();
        let provider_and_host = match openapi::display_origin(&ai.effective_base_url()) {
            Some(origin) => format!("AI · {provider} · {origin}"),
            None => format!("AI · {provider}"),
        };
        body = body.push(
            text(provider_and_host)
                .size(12)
                .color(palette.text_secondary),
        );
    }

    let mcp_port = state
        .mcp_server_bound_port
        .unwrap_or(state.config.mcp_server.port);
    let paths = spec["paths"].as_object().expect("OpenAPI paths");
    for tag in spec["tags"].as_array().expect("OpenAPI tags") {
        let tag = tag["name"].as_str().expect("tag name");
        body = body.push(
            text(tag)
                .size(14)
                .font(theme::font_semibold())
                .color(palette.text_primary),
        );
        for (path, item) in paths {
            for method in ["get", "post", "put", "patch", "delete"] {
                let operation = &item[method];
                if operation["tags"][0].as_str() != Some(tag) {
                    continue;
                }
                let id = format!("{method} {path}");
                body = body.push(operation_card(
                    path,
                    method,
                    id,
                    settings.expanded_api_operation.as_deref(),
                    operation,
                    mcp_port,
                    palette,
                    lang,
                ));
            }
        }
    }
    body.into()
}

fn operation_card<'a>(
    path: &'static str,
    method: &str,
    id: String,
    expanded: Option<&str>,
    operation: &'static Value,
    mcp_port: u16,
    palette: &ChatworkPalette,
    lang: Language,
) -> Element<'a, UiMessage> {
    let is_open = expanded == Some(id.as_str());
    let method_color = if method == "get" {
        palette.accent_primary
    } else {
        palette.success
    };
    let header = button(
        row![
            container(
                text(method.to_ascii_uppercase())
                    .font(theme::font_bold())
                    .size(11)
                    .color(method_color)
            )
            .padding([3, 6])
            .width(Length::Fixed(46.0))
            .style(theme::muted_badge),
            column![
                text(path)
                    .font(theme::font_mono())
                    .size(12)
                    .color(palette.text_primary)
                    .wrapping(text::Wrapping::WordOrGlyph),
                text(operation["summary"].as_str().unwrap_or_default())
                    .size(11)
                    .color(palette.text_secondary),
            ]
            .spacing(3)
            .width(Length::Fill),
            icons::icon(
                if is_open {
                    icons::chevron_down()
                } else {
                    icons::chevron_right()
                },
                13.0,
                palette.text_secondary,
            ),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding(8)
    .width(Length::Fill)
    .style(theme::ghost_button)
    .on_press(UiMessage::SettingsApiOperationToggled(id));

    let body = if is_open {
        column![
            header,
            operation_details(operation, mcp_port, palette, lang)
        ]
    } else {
        column![header]
    };
    container(body)
        .width(Length::Fill)
        .style(theme::card)
        .into()
}

fn operation_details<'a>(
    operation: &'static Value,
    mcp_port: u16,
    palette: &ChatworkPalette,
    lang: Language,
) -> Element<'a, UiMessage> {
    let mut details = column![].spacing(8).width(Length::Fill);
    if let Some(description) = operation["description"].as_str() {
        details = details.push(text(description).size(12).color(palette.text_secondary));
    }
    if let Some(servers) = operation["servers"].as_array() {
        details = details.push(heading(
            label(lang, "Máy chủ", "Servers", "サーバー"),
            palette,
        ));
        for server in servers {
            let url = if operation["tags"][0] == "MCP Server" {
                format!("http://127.0.0.1:{mcp_port}")
            } else {
                server["url"].as_str().unwrap_or_default().to_owned()
            };
            details = details.push(
                text(url)
                    .font(theme::font_mono())
                    .size(11)
                    .color(palette.text_secondary)
                    .wrapping(text::Wrapping::WordOrGlyph),
            );
        }
    }

    details = details.push(heading(
        label(lang, "Tham số", "Parameters", "パラメーター"),
        palette,
    ));
    let no_params = label(
        lang,
        "Không có tham số",
        "No parameters",
        "パラメーターなし",
    );
    let params = operation["parameters"]
        .as_array()
        .filter(|values| !values.is_empty());
    if let Some(params) = params {
        for parameter in params {
            let required = if parameter["required"] == true {
                label(lang, "bắt buộc", "required", "必須")
            } else {
                label(lang, "tùy chọn", "optional", "任意")
            };
            let name = parameter["name"].as_str().unwrap_or_default();
            let location = parameter["in"].as_str().unwrap_or_default();
            let kind = parameter["schema"]["type"].as_str().unwrap_or_default();
            let description = parameter["description"].as_str().unwrap_or_default();
            details = details.push(
                column![
                    text(format!("{name}  ·  {location}  ·  {kind}  ·  {required}"))
                        .font(theme::font_mono())
                        .size(11)
                        .color(palette.text_primary)
                        .wrapping(text::Wrapping::WordOrGlyph),
                    text(description).size(11).color(palette.text_secondary),
                ]
                .spacing(2),
            );
        }
    } else {
        details = details.push(text(no_params).size(12).color(palette.text_secondary));
    }
    if let Some(security) = operation["security"]
        .as_array()
        .filter(|items| !items.is_empty())
    {
        let schemes: Vec<_> = security
            .iter()
            .filter_map(Value::as_object)
            .flat_map(|schemes| schemes.keys())
            .map(|name| match name.as_str() {
                "chatworkSession" | "geminiWebSession" => "Cookie",
                "bearerAuth" => "Authorization: Bearer",
                "geminiKey" => "x-goog-api-key",
                "anthropicKey" => "x-api-key",
                "mcpKey" => "key (query)",
                other => other,
            })
            .collect();
        let title = label(lang, "Xác thực", "Authentication", "認証");
        details = details.push(
            text(format!("{title} · {}", schemes.join(" / ")))
                .size(12)
                .color(palette.text_secondary),
        );
    }

    if let Some(content) = operation["requestBody"]["content"].as_object() {
        details = details.push(heading(
            label(lang, "Nội dung request", "Request body", "リクエスト本文"),
            palette,
        ));
        for (media_type, media) in content {
            details = details.push(media_details(media_type, media, palette, lang));
        }
    }

    details = details.push(heading(
        label(lang, "Phản hồi", "Responses", "レスポンス"),
        palette,
    ));
    if let Some(responses) = operation["responses"].as_object() {
        for (status, response) in responses {
            let description = response["description"].as_str().unwrap_or_default();
            details = details.push(
                text(format!("{status}  ·  {description}"))
                    .size(12)
                    .color(palette.text_primary),
            );
            if let Some(headers) = response["headers"].as_object() {
                for (name, header) in headers {
                    let kind = header["schema"]["type"].as_str().unwrap_or_default();
                    details = details.push(
                        text(format!("Header · {name} · {kind}"))
                            .size(11)
                            .color(palette.text_secondary),
                    );
                }
            }
            if let Some(content) = response["content"].as_object() {
                for (media_type, media) in content {
                    details = details.push(media_details(media_type, media, palette, lang));
                }
            }
        }
    }
    container(details)
        .padding([5, 12])
        .width(Length::Fill)
        .into()
}

fn media_details<'a>(
    media_type: &'static str,
    media: &'static Value,
    palette: &ChatworkPalette,
    lang: Language,
) -> Element<'a, UiMessage> {
    let mut fields = column![text(media_type)
        .font(theme::font_mono())
        .size(11)
        .color(palette.accent_primary),]
    .spacing(5)
    .width(Length::Fill);
    if let Some(schema) = media.get("schema") {
        let pdata_schema = schema["properties"]["pdata"].get("contentSchema");
        let schema_label = if pdata_schema.is_some() {
            "Schema · pdata (JSON)"
        } else {
            "Schema"
        };
        fields = fields.push(text(schema_label).size(11).color(palette.text_secondary));
        fields = fields.push(json_block(pdata_schema.unwrap_or(schema), palette));
    }
    if let Some(example) = media.get("example") {
        let heading = label(lang, "Ví dụ", "Example", "例");
        fields = fields.push(text(heading).size(11).color(palette.text_secondary));
        if let Some(value) = example["pdata"]
            .as_str()
            .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
        {
            fields = fields.push(json_block(&value, palette));
        } else {
            fields = fields.push(json_block(example, palette));
        }
    }
    if let Some(examples) = media["examples"].as_object() {
        for (name, example) in examples {
            if let Some(value) = example.get("value") {
                fields = fields.push(text(name).size(11).color(palette.text_secondary));
                fields = fields.push(json_block(value, palette));
            }
        }
    }
    fields.into()
}

fn json_block<'a>(value: &Value, palette: &ChatworkPalette) -> Element<'a, UiMessage> {
    container(
        text(serde_json::to_string_pretty(value).expect("OpenAPI JSON"))
            .font(theme::font_mono())
            .size(11)
            .color(palette.text_primary)
            .wrapping(text::Wrapping::WordOrGlyph),
    )
    .padding(7)
    .width(Length::Fill)
    .style(theme::subtle_card)
    .into()
}

fn heading<'a>(title: &'static str, palette: &ChatworkPalette) -> Element<'a, UiMessage> {
    text(title)
        .size(13)
        .font(theme::font_semibold())
        .color(palette.text_primary)
        .into()
}

fn label(lang: Language, vi: &'static str, en: &'static str, ja: &'static str) -> &'static str {
    match lang {
        Language::Vi => vi,
        Language::En => en,
        Language::Ja => ja,
    }
}
