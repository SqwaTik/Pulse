# Pulse для нейросетей (MCP)

`pulse.exe --mcp` — MCP-сервер (stdio). Через него Claude Code, Codex, Cursor и др. могут
смотреть логи, менять настройки, проверять конфиг ядра. Окно Pulse подхватывает изменённые
настройки за ~2 секунды и само переподключается.

Ссылки подписок, адреса серверов и ключи **не выдаются**: в логах URL вырезаны, в конфиге
замаскированы, подписки отображаются по идентификатору. При добавлении HTTPS-ссылка передаётся клиенту MCP. Не публикуйте историю команд.

## Подключение

Путь к exe: обычно `%LOCALAPPDATA%\Programs\Pulse\pulse.exe` (если ставили установщиком).

**Claude Code**
```
claude mcp add pulse -- "%LOCALAPPDATA%\Programs\Pulse\pulse.exe" --mcp
```

**Codex** (`~/.codex/config.toml`)
```toml
[mcp_servers.pulse]
command = 'C:\Users\<вы>\AppData\Local\Programs\Pulse\pulse.exe'
args = ["--mcp"]
```

**Cursor / Claude Desktop / другие** (`mcp.json`)
```json
{ "mcpServers": { "pulse": { "command": "C:\\...\\pulse.exe", "args": ["--mcp"] } } }
```

## Инструменты

| Инструмент | Что делает |
|---|---|
| `edit_app` | process (имя .exe), enabled. Режим задаётся через set_settings |
| `list_subscriptions` | id подписок в порядке загрузки |
| `add_subscription`, `remove_subscription` | добавить по url (HTTPS), удалить по id |
| `favorite`, `select_server` | id из list_servers и enabled для избранного. Для автоматического выбора передайте id = auto |
| `status` | версия, режим, служба, число подписок, последние ошибки |
| `logs {source, lines, grep}` | хвост лога: `app`, `service`, `core` |
| `get_settings` | все настройки (подписки скрыты) |
| `set_settings {changes}` | изменить настройки, напр. `{"mode":"Tun","dns":"cloudflare"}` |
| `list_servers {filter}` | серверы: имя, страна, протокол, LTE, избранное |
| `check_config {mode, show}` | собрать конфиг sing-box и проверить `sing-box check`; `show` — замаскированный JSON |
| `export_routing` / `import_routing {link}` | маршруты ссылкой `pulse://routing/…` |

## Примеры запросов агенту

- «Почему Pulse не подключается? Посмотри логи и статус».
- «Пусти Telegram и Discord через VPN, остальное напрямую» → `set_settings` с `apps_mode`/`apps`.
- «Проверь, валиден ли конфиг в режиме TUN».

## Поля настроек

`mode` (`Auto`/`Service`/`Proxy`), `auto_server`, `selected`, `bypass_lan`, `ru_direct`, `block_ads`,
`apps_mode` (`All`/`Exclude`/`Only`), `apps` (имена exe), `dns`, `tun_stack`, `mtu`, `ipv6`,
`strict_route`, `allow_lan`, `tcp_fast_open`, `proxy_port`, `favorites` и др. — полный список
отдаёт `get_settings`.
