/// Multi-language localization engine for WePost.
/// Supports Simplified Chinese (`zh-CN` / legacy `zh`), Traditional Chinese (`zh-TW`),
/// English (`en`), Japanese (`ja`), Russian (`ru`), and Korean (`ko`).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Locale {
    ZhCn,
    ZhTw,
    En,
    Ja,
    Ru,
    Ko,
}

/// Supported locales for the Settings language dropdown: `(code, native_name, english_hint)`.
pub const SUPPORTED_LOCALES: &[(&str, &str, &str)] = &[
    ("zh-CN", "简体中文", "Simplified Chinese"),
    ("zh-TW", "繁體中文", "Traditional Chinese"),
    ("en", "English", "English"),
    ("ja", "日本語", "Japanese"),
    ("ru", "Русский", "Russian"),
    ("ko", "한국어", "Korean"),
];

pub fn parse_locale(lang: &str) -> Locale {
    match lang.trim().to_ascii_lowercase().as_str() {
        "zh-tw" | "zh-hant" | "zh_tw" | "tw" => Locale::ZhTw,
        "en" | "en-us" | "en-gb" => Locale::En,
        "ja" | "ja-jp" | "jp" => Locale::Ja,
        "ru" | "ru-ru" => Locale::Ru,
        "ko" | "ko-kr" | "kr" => Locale::Ko,
        _ => Locale::ZhCn,
    }
}

pub fn normalize_lang_code(lang: &str) -> &'static str {
    match parse_locale(lang) {
        Locale::ZhCn => "zh-CN",
        Locale::ZhTw => "zh-TW",
        Locale::En => "en",
        Locale::Ja => "ja",
        Locale::Ru => "ru",
        Locale::Ko => "ko",
    }
}

pub fn locale_display_name(lang: &str) -> &'static str {
    match parse_locale(lang) {
        Locale::ZhCn => "简体中文",
        Locale::ZhTw => "繁體中文",
        Locale::En => "English",
        Locale::Ja => "日本語",
        Locale::Ru => "Русский",
        Locale::Ko => "한국어",
    }
}

/// Localizes theme preset title & description across all 6 languages.
pub fn theme_preset_label(lang: &str, id: &str) -> (&'static str, &'static str) {
    let loc = parse_locale(lang);
    match id {
        "antigravity" => match loc {
            Locale::ZhCn => (
                "Antigravity · 极简通透",
                "默认推荐 · 纯白画布、冷灰侧栏与克制科技蓝",
            ),
            Locale::ZhTw => (
                "Antigravity · 極簡通透",
                "預設推薦 · 純白畫布、冷灰側欄與克制科技藍",
            ),
            Locale::En => (
                "Antigravity · Crisp Air",
                "Default · Pure white canvas, mist sidebar & refined tech blue",
            ),
            Locale::Ja => (
                "Antigravity · クリア",
                "標準推奨 · 純白キャンバス、クールグレー側欄、上品なブルー",
            ),
            Locale::Ru => (
                "Antigravity · Воздушный",
                "По умолчанию · Белый холст, мягкая панель и чистый синий",
            ),
            Locale::Ko => (
                "Antigravity · 클린 에어",
                "기본 권장 · 순백 캔버스, 쿨그레이 사이드바와 테크 블루",
            ),
        },
        "linear" => match loc {
            Locale::ZhCn => (
                "Linear · 极简冷峻",
                "Yaak / Linear 风格 · 深邃石墨与贴底标签",
            ),
            Locale::ZhTw => (
                "Linear · 極簡冷峻",
                "Yaak / Linear 風格 · 深邃石墨與貼底標籤",
            ),
            Locale::En => (
                "Linear · Precision",
                "Yaak / Linear inspired · Crisp graphite & attached tabs",
            ),
            Locale::Ja => (
                "Linear · ミニマル",
                "Linear風 · 鋭いグラファイトと一体型タブ",
            ),
            Locale::Ru => ("Linear · Строгий", "В стиле Linear · Графит и чёткие линии"),
            Locale::Ko => (
                "Linear · 미니멀",
                "Linear 스타일 · 깔끔한 그래파이트와 밀착 탭",
            ),
        },
        "bruno" => match loc {
            Locale::ZhCn => ("Bruno · 温润克制", "Bruno / Arc 风格 · 暖炭琥珀与浮层圆角"),
            Locale::ZhTw => ("Bruno · 溫潤克制", "Bruno / Arc 風格 · 暖炭琥珀與浮層圓角"),
            Locale::En => (
                "Bruno · Craft",
                "Bruno / Arc inspired · Warm charcoal amber & framed canvas",
            ),
            Locale::Ja => (
                "Bruno · クラフト",
                "Bruno風 · 暖かなアンバーと角丸フロート設計",
            ),
            Locale::Ru => (
                "Bruno · Тёплый крафт",
                "В стиле Bruno · Янтарный акцент и мягкие углы",
            ),
            Locale::Ko => (
                "Bruno · 크래프트",
                "Bruno 스타일 · 따뜻한 앰버와 둥근 플로팅 캔버스",
            ),
        },
        "fluent" => match loc {
            Locale::ZhCn => (
                "Fluent · Windows 11 云母",
                "Windows 11 Fluent Design · 云母灰层与微软曜石蓝",
            ),
            Locale::ZhTw => (
                "Fluent · Windows 11 雲母",
                "Windows 11 Fluent Design · 雲母灰層與微軟曜石藍",
            ),
            Locale::En => (
                "Fluent · Windows 11 Mica",
                "Windows 11 Fluent Design · Mica layers & Microsoft Blue",
            ),
            Locale::Ja => (
                "Fluent · Windows 11 Mica",
                "Windows 11 Fluent Design · マイカ質感とブルー",
            ),
            Locale::Ru => (
                "Fluent · Windows 11 Mica",
                "Windows 11 Fluent Design · Слои Mica и синий акцент",
            ),
            Locale::Ko => (
                "Fluent · Windows 11 Mica",
                "Windows 11 Fluent Design · 마이카 레이어와 블루 포인트",
            ),
        },
        "nordic" => match loc {
            Locale::ZhCn => ("Nordic · 冰川清透", "北欧清透雾蓝 · 冷静克制高对比"),
            Locale::ZhTw => ("Nordic · 冰川清透", "北歐清透霧藍 · 冷靜克制高對比"),
            Locale::En => (
                "Nordic · Glacier",
                "Crisp glacier mist & calm cobalt high contrast",
            ),
            Locale::Ja => (
                "Nordic · グレイシャー",
                "北欧の氷河ブルー · 静謐で高コントラスト",
            ),
            Locale::Ru => (
                "Nordic · Ледник",
                "Скандинавский голубой · Спокойный контраст",
            ),
            Locale::Ko => ("Nordic · 글레이셔", "북유럽 빙하 블루 · 차분한 고대비 테마"),
        },
        "matcha" => match loc {
            Locale::ZhCn => ("Matcha · 青绿护眼", "豆沙青绿护眼画布 · 森林翡翠低疲劳配色"),
            Locale::ZhTw => ("Matcha · 青綠護眼", "豆沙青綠護眼畫布 · 森林翡翠低疲勞配色"),
            Locale::En => (
                "Matcha · Eye-Care Green",
                "Soothing sage-celadon canvas & botanical emerald accent",
            ),
            Locale::Ja => (
                "Matcha · 抹茶アイケア",
                "目に優しいセージグリーンと深緑アクセント",
            ),
            Locale::Ru => (
                "Matcha · Зелёный комфорт",
                "Мягкий шалфейный фон и изумрудный акцент для глаз",
            ),
            Locale::Ko => (
                "Matcha · 그린 아이케어",
                "눈이 편안한 세이지 그린 캔버스와 에메랄드 포인트",
            ),
        },
        "warm" => match loc {
            Locale::ZhCn => ("Warm · 暖纸陶土", "护眼暖白纸感 · 陶土琥珀温润质感"),
            Locale::ZhTw => ("Warm · 暖紙陶土", "護眼暖白紙感 · 陶土琥珀溫潤質感"),
            Locale::En => (
                "Warm · Terracotta",
                "Eye-friendly ivory paper & warm terracotta accents",
            ),
            Locale::Ja => ("Warm · テラコッタ", "目に優しい暖白紙とテラコッタの質感"),
            Locale::Ru => (
                "Warm · Терракота",
                "Тёплая бумага для глаз и терракотовый акцент",
            ),
            Locale::Ko => (
                "Warm · 테라코타",
                "눈이 편한 아이보리 종이 질감과 테라코타 포인트",
            ),
        },
        _ => ("Antigravity", "Default theme"),
    }
}

/// Main UI translation function.
/// - `zh-CN` returns `zh`
/// - `en` returns `en`
/// - `zh-TW`, `ja`, `ru`, `ko` look up `zh` in the 6-locale dictionary and fall back gracefully.
pub fn tr<'a>(lang: &str, zh: &'a str, en: &'a str) -> &'a str {
    let loc = parse_locale(lang);
    match loc {
        Locale::ZhCn => zh,
        Locale::En => en,
        Locale::ZhTw | Locale::Ja | Locale::Ru | Locale::Ko => {
            if let Some(hit) = lookup_multi(loc, zh) {
                hit
            } else if loc == Locale::ZhTw {
                zh
            } else {
                en
            }
        }
    }
}

/// Convenience helper for translating a Chinese-only literal across all locales.
#[allow(dead_code)]
pub fn tz<'a>(lang: &str, zh: &'a str) -> &'a str {
    let loc = parse_locale(lang);
    if loc == Locale::ZhCn {
        return zh;
    }
    if let Some(hit) = lookup_multi(loc, zh) {
        return hit;
    }
    zh
}

/// Look up `(zh_tw, en, ja, ru, ko)` by Simplified Chinese key.
fn lookup_multi(loc: Locale, zh: &str) -> Option<&'static str> {
    let entry: (&str, &str, &str, &str, &str) = match zh {
        // Core navigation & tabs
        "集合" => ("集合", "Collections", "コレクション", "Коллекции", "컬렉션"),
        "历史" => ("歷史", "History", "履歴", "История", "기록"),
        "参数" => ("參數", "Params", "パラメータ", "Параметры", "파라미터"),
        "请求体" => ("請求體", "Body", "ボディ", "Тело", "본문"),
        "请求头" => ("請求頭", "Headers", "ヘッダー", "Заголовки", "헤더"),
        "认证" => ("認證", "Auth", "認証", "Авторизация", "인증"),
        "脚本" => ("腳本", "Scripts", "スクリプト", "Скрипты", "스크립트"),
        "文档" => ("文件", "Docs", "ドキュメント", "Документация", "문서"),
        "响应示例" => ("回應範例", "Example", "レスポンス例", "Пример", "응답 예시"),
        "更多" => ("更多", "More", "その他", "Ещё", "더보기"),
        "响应体" => ("回應體", "Body", "レスポンス", "Ответ", "응답"),
        "响应头" => ("回應頭", "Headers", "ヘッダー", "Заголовки", "헤더"),
        "时间线" => (
            "時間線",
            "Timeline",
            "タイムライン",
            "Хронология",
            "타임라인",
        ),
        "断言" => ("斷言", "Tests", "テスト", "Тесты", "테스트"),
        "控制台" => ("主控台", "Console", "コンソール", "Консоль", "콘솔"),
        "发送" => ("傳送", "Send", "送信", "Отправить", "전송"),
        "取消" => ("取消", "Cancel", "キャンセル", "Отмена", "취소"),
        "保存" => ("儲存", "Save", "保存", "Сохранить", "저장"),
        "删除" => ("刪除", "Delete", "削除", "Удалить", "삭제"),
        "关闭" => ("關閉", "Close", "閉じる", "Закрыть", "닫기"),
        "确定" => ("確定", "Confirm", "確定", "ОК", "확인"),
        "还原" => ("還原", "Reset", "リセット", "Сбросить", "초기화"),
        "刷新" => ("重新整理", "Refresh", "更新", "Обновить", "새로고침"),
        "复制" => ("複製", "Copy", "コピー", "Копировать", "복사"),
        "美化" => ("美化", "Format", "整形", "Формат", "정렬"),
        "新建集合" => (
            "新增集合",
            "New Collection",
            "新規コレクション",
            "Новая коллекция",
            "새 컬렉션",
        ),
        "新建请求" => (
            "新增請求",
            "New Request",
            "新規リクエスト",
            "Новый запрос",
            "새 요청",
        ),
        "新建文件夹" => (
            "新增資料夾",
            "New Folder",
            "新規フォルダ",
            "Новая папка",
            "새 폴더",
        ),
        "新建标签页" => (
            "新增分頁",
            "New Tab",
            "新しいタブ",
            "Новая вкладка",
            "새 탭",
        ),
        "暂无匹配接口" => (
            "無符合的介面",
            "No matching requests",
            "一致するリクエストがありません",
            "Запросы не найдены",
            "일치하는 요청 없음",
        ),
        "清空搜索" => (
            "清空搜尋",
            "Clear Search",
            "検索をクリア",
            "Очистить поиск",
            "검색 지우기",
        ),

        // Settings nav & headers
        "偏好设置" => (
            "偏好設定",
            "Preferences",
            "環境設定",
            "Настройки",
            "환경설정",
        ),
        "偏好设置..." => (
            "偏好設定...",
            "Preferences...",
            "環境設定...",
            "Настройки...",
            "환경설정...",
        ),
        "退出 WePost" => (
            "結束 WePost",
            "Quit WePost",
            "WePost を終了",
            "Выйти из WePost",
            "WePost 종료",
        ),
        "外观" => ("外觀", "Appearance", "外観", "Внешний вид", "외관"),
        "水印" => ("浮水印", "Watermark", "透かし", "Водяной знак", "워터마크"),
        "网络" => ("網路", "Network", "ネットワーク", "Сеть", "네트워크"),
        "插件" => ("外掛", "Plugins", "プラグイン", "Плагины", "플러그인"),
        "数据迁移" => (
            "資料遷移",
            "Data & Export",
            "データ移行",
            "Данные и экспорт",
            "데이터 및 내보내기",
        ),
        "关于" => ("關於", "About", "情報", "О программе", "정보"),

        // Appearance settings
        "明暗模式" => (
            "明暗模式",
            "Theme Mode",
            "テーマモード",
            "Режим темы",
            "테마 모드",
        ),
        "切换浅色 / 深色原生 GPU 主题" => (
            "切換淺色 / 深色原生 GPU 主題",
            "Switch Light / Dark native GPU theme",
            "ライト / ダークのネイティブ GPU テーマを切替",
            "Переключение светлой / тёмной GPU-темы",
            "라이트 / 다크 네이티브 GPU 테마 전환",
        ),
        "跟随系统" => ("跟隨系統", "System", "システム", "Системная", "시스템"),
        "浅色" => ("淺色", "Light", "ライト", "Светлая", "라이트"),
        "深色" => ("深色", "Dark", "ダーク", "Тёмная", "다크"),
        "界面语言" => (
            "介面語言",
            "Language",
            "表示言語",
            "Язык интерфейса",
            "인터페이스 언어",
        ),
        "选择界面显示语言（支持中/英/日/俄/韩等）" => (
            "選擇介面顯示語言（支援簡繁中/英/日/俄/韓等）",
            "Choose display language (ZH / EN / JA / RU / KO)",
            "表示言語を選択（日本語・中国語・英語・ロシア語・韓国語）",
            "Выберите язык интерфейса (RU / EN / ZH / JA / KO)",
            "표시 언어 선택 (한국어 / 중국어 / 영어 / 일본어 / 러시아어)",
        ),
        "参数 / 请求头显示「备注」列" => (
            "參數 / 請求頭顯示「備註」欄",
            "Show Description Column",
            "パラメータ / ヘッダーに「備考」列を表示",
            "Показывать столбец «Описание»",
            "파라미터 / 헤더에 '설명' 열 표시",
        ),
        "默认隐藏以保持表格简洁，开启后可为每条参数和请求头填写说明" => {
            (
                "預設隱藏以保持表格簡潔，開啟後可為每條參數和請求頭填寫說明",
                "Hidden by default; enable to add notes for each param/header",
                "既定は非表示。オンにすると各項目にメモを記入できます",
                "Скрыто по умолчанию; включите для заметок к полям",
                "기본 숨김; 활성화하면 각 항목에 설명을 입력할 수 있습니다",
            )
        }
        "隐藏" => ("隱藏", "Hide", "非表示", "Скрыть", "숨김"),
        "显示" => ("顯示", "Show", "表示", "Показать", "표시"),
        "减少界面动效" => (
            "減少介面動效",
            "Reduce Motion",
            "視差効果を減らす",
            "Уменьшить анимации",
            "모션 줄이기",
        ),
        "关闭弹簧与过渡动画，适合低功耗或偏好即时响应的用户" => (
            "關閉彈簧與過渡動畫，適合低功耗或偏好即時回應的使用者",
            "Disable spring & transition animations for instant UI response",
            "スプリングやフェードアニメーションを無効化します",
            "Отключить пружинные и плавные переходы интерфейса",
            "스프링 및 전환 애니메이션을 꺼서 즉각 반응하도록 합니다",
        ),
        "界面风格与配色预设" => (
            "介面風格與配色預設",
            "UI Style & Theme Preset",
            "UI スタイルとテーマ",
            "Стиль и цветовая тема",
            "UI 스타일 및 테마 프리셋",
        ),
        "默认推荐" => ("預設推薦", "Default", "標準推奨", "По умолч.", "기본 권장"),
        "请求区常驻标签页" => (
            "請求區常駐分頁",
            "Pinned Request Tabs",
            "固定表示するリクエストタブ",
            "Закреплённые вкладки запроса",
            "고정 요청 탭",
        ),
        "未勾选的次要标签会自动收纳到「更多 ▾」菜单中，保持界面清爽" => {
            (
                "未勾選的次要分頁會自動收納到「更多 ▾」選單中，保持介面清爽",
                "Unchecked tabs tuck into the More menu to keep the bar clean",
                "未選択のタブは「その他 ▾」に格納されます",
                "Неотмеченные вкладки скрываются в меню «Ещё ▾»",
                "선택 해제된 탭은 '더보기 ▾' 메뉴에 정리됩니다",
            )
        }
        "显示顶部工作区切换器" => (
            "顯示頂部工作區切換器",
            "Show Workspace Switcher",
            "ワークスペース切替を表示",
            "Показывать переключатель пространств",
            "작업 공간 전환기 표시",
        ),
        "只使用单一工作区时可关闭，让顶栏更简洁" => (
            "只使用單一工作區時可關閉，讓頂欄更簡潔",
            "Turn off when using a single workspace for a cleaner titlebar",
            "単一ワークスペース時はオフにしてタイトルバーを簡潔にできます",
            "Отключите при одном пространстве для чистоты заголовка",
            "단일 작업 공간만 사용할 때 끄면 상단바가 깔끔해집니다",
        ),

        // Watermark Studio
        "水印模式" => (
            "浮水印模式",
            "Watermark Mode",
            "透かしモード",
            "Режим водяного знака",
            "워터마크 모드",
        ),
        "标准预设" => (
            "標準預設",
            "Preset Studio",
            "プリセット",
            "Пресеты",
            "프리셋 모드",
        ),
        "自定义样式插件 (SVG)" => (
            "自訂樣式外掛 (SVG)",
            "Custom Style Plugin (SVG)",
            "カスタム SVG プラグイン",
            "Плагин стиля (SVG)",
            "커스텀 스타일 플러그인 (SVG)",
        ),
        "主文案（支持回车换行）" => (
            "主文案（支援 Enter 換行）",
            "Primary Text (Multiline)",
            "メインテキスト（改行可）",
            "Основной текст (многострочный)",
            "기본 텍스트 (줄바꿈 지원)",
        ),
        "主文案" => (
            "主文案",
            "Primary Text",
            "メインテキスト",
            "Основной текст",
            "기본 텍스트",
        ),
        "副文案（英文艺术字 / 变量）" => (
            "副文案（英文藝術字 / 變數）",
            "Subtitle (Artistic / Vars)",
            "サブタイトル（装飾・変数）",
            "Подзаголовок (стиль / перем.)",
            "부제목 (아트 폰트 / 변수)",
        ),
        "主字风格" => (
            "主字風格",
            "Main Style",
            "メインスタイル",
            "Стиль шрифта",
            "기본 스타일",
        ),
        "杂志艺术体 Editorial" => (
            "雜誌藝術體 Editorial",
            "Editorial Italic",
            "エディトリアル斜体",
            "Журнальный курсив",
            "에디토리얼 이탤릭",
        ),
        "宽距无衬线 Tracked" => (
            "寬距無襯線 Tracked",
            "Tracked Uppercase",
            "ワイドトラッキング",
            "Разреженный гротеск",
            "와이드 산세리프",
        ),
        "杂志斜体衬线 Italic" => (
            "雜誌斜體襯線 Italic",
            "Editorial Serif Italic",
            "エディトリアル斜体",
            "Курсив с засечками",
            "에디토리얼 세리프",
        ),
        "主副标题间分隔线" => (
            "主副標題間分隔線",
            "Divider Hairline",
            "区切り線を表示",
            "Разделительная линия",
            "구분선 표시",
        ),
        "检查更新" => (
            "檢查更新",
            "Check for Updates",
            "アップデート確認",
            "Проверить обновления",
            "업데이트 확인",
        ),
        "软件更新" => (
            "軟體更新",
            "Software Update",
            "ソフトウェアアップデート",
            "Обновление ПО",
            "소프트웨어 업데이트",
        ),
        "版本说明" => (
            "版本說明",
            "Release Notes",
            "リリースノート",
            "Описание релиза",
            "릴리스 노트",
        ),
        "一键更新并重启" => (
            "一鍵更新並重新啟動",
            "Update & Relaunch",
            "更新して再起動",
            "Обновить и перезапустить",
            "업데이트 후 재시작",
        ),
        "极简无衬线" => ("極簡無襯線", "Minimal", "ミニマル", "Минимал", "미니멀"),
        "雅致衬线" => ("雅致襯線", "Serif", "セリフ", "С засечками", "세리프"),
        "极客等宽" => ("極客等寬", "Mono", "等幅", "Моно", "모노"),
        "双线印章" => ("雙線印章", "Stamp", "スタンプ", "Штамп", "스탬프"),
        "副字英文艺术体" => (
            "副字英文藝術體",
            "Subtitle Font",
            "サブフォント",
            "Шрифт подзаголовка",
            "부제목 폰트",
        ),
        "奢华衬线 Didot" => ("奢華襯線 Didot", "Didot", "Didot", "Didot", "Didot"),
        "艺术花体 Script" => ("藝術花體 Script", "Script", "Script", "Script", "Script"),
        "现代几何 Futura" => ("現代幾何 Futura", "Futura", "Futura", "Futura", "Futura"),
        "工程等宽 Mono" => ("工程等寬 Mono", "Mono", "Mono", "Mono", "Mono"),
        "角度" => ("角度", "Angle", "角度", "Угол", "각도"),
        "字号" => ("字號", "Size", "サイズ", "Размер", "크기"),
        "小" => ("小", "S", "小", "S", "소"),
        "中" => ("中", "M", "中", "M", "중"),
        "大" => ("大", "L", "大", "L", "대"),
        "浓度" => ("濃度", "Opacity", "透明度", "Прозрачность", "투명도"),
        "极淡" => ("極淡", "Low", "薄い", "Слабая", "연함"),
        "适中" => ("適中", "Med", "標準", "Средняя", "보통"),
        "清晰" => ("清晰", "High", "濃い", "Высокая", "선명"),
        "密度" => ("密度", "Density", "密度", "Плотность", "밀도"),
        "稀疏" => ("稀疏", "Sparse", "疎", "Редкая", "넓게"),
        "紧凑" => ("緊湊", "Dense", "密", "Плотная", "촘촘히"),
        "关闭水印" => (
            "關閉浮水印",
            "Disable Watermark",
            "透かしをオフ",
            "Отключить",
            "워터마크 끄기",
        ),
        "应用水印" => (
            "套用浮水印",
            "Apply Watermark",
            "透かしを適用",
            "Применить",
            "워터마크 적용",
        ),
        "取消更改" => ("取消變更", "Discard", "変更を破棄", "Отменить", "변경 취소"),
        "保存为插件" => (
            "儲存為外掛",
            "Save as Plugin",
            "プラグイン保存",
            "Сохранить плагин",
            "플러그인 저장",
        ),
        "弹窗也叠加水印" => (
            "彈窗也疊加浮水印",
            "Overlay on Modals",
            "モーダル上にも表示",
            "Поверх окон",
            "모달 위에도 표시",
        ),
        "实时预览 · 待应用" => (
            "即時預覽 · 待套用",
            "Live Preview · Pending Apply",
            "プレビュー · 未適用",
            "Предпросмотр · Не применено",
            "미리보기 · 적용 대기",
        ),
        "当前已生效" => ("目前已生效", "Active", "適用中", "Активен", "적용됨"),
        "效果示例（编辑后点击「应用水印」生效）" => (
            "效果範例（編輯後點擊「套用浮水印」生效）",
            "Sample Preview (Click Apply Watermark to activate)",
            "サンプル（編集後に「透かしを適用」を押してください）",
            "Пример (нажмите «Применить» для активации)",
            "샘플 미리보기 (편집 후 '워터마크 적용'을 클릭하세요)",
        ),
        "自定义 SVG 样式代码（可让 AI 编写并粘贴，类似博客园自定义样式插件）" => {
            (
                "自訂 SVG 樣式代碼（可讓 AI 撰寫並貼上，類似部落格園自訂樣式外掛）",
                "Custom SVG Style Template (AI-writable plugin snippet)",
                "カスタム SVG テンプレート（AI 生成スタイルを貼付可能）",
                "Пользовательский SVG-шаблон (плагин стиля для ИИ)",
                "커스텀 SVG 스타일 템플릿 (AI 작성 스타일 플러그인)",
            )
        }
        "内置 AI 风格模板" => (
            "內建 AI 風格範本",
            "Built-in Style Plugins",
            "内蔵スタイルテンプレート",
            "Встроенные шаблоны",
            "내장 스타일 플러그인",
        ),

        // Tooltips & actions
        "切换为上下分栏" => (
            "切換為上下分欄",
            "Switch to Vertical Split",
            "上下分割に切替",
            "Вертикальное разделение",
            "상하 분할로 전환",
        ),
        "切换为左右分栏" => (
            "切換為左右分欄",
            "Switch to Horizontal Split",
            "左右分割に切替",
            "Горизонтальное разделение",
            "좌우 분할로 전환",
        ),
        "隐藏侧边栏" => (
            "隱藏側邊欄",
            "Hide Sidebar",
            "サイドバーを隠す",
            "Скрыть боковую панель",
            "사이드바 숨기기",
        ),
        "显示侧边栏" => (
            "顯示側邊欄",
            "Show Sidebar",
            "サイドバーを表示",
            "Показать боковую панель",
            "사이드바 표시",
        ),
        "切换为浅色模式" => (
            "切換為淺色模式",
            "Switch to Light Mode",
            "ライトモードに切替",
            "Светлая тема",
            "라이트 모드로 전환",
        ),
        "切换为深色模式" => (
            "切換為深色模式",
            "Switch to Dark Mode",
            "ダークモードに切替",
            "Тёмная тема",
            "다크 모드로 전환",
        ),
        "搜索接口名或 URL..." => (
            "搜尋介面名稱或 URL...",
            "Search requests or URL...",
            "リクエスト名や URL を検索...",
            "Поиск запросов или URL...",
            "요청 이름 또는 URL 검색...",
        ),
        "展开顶层集合" => (
            "展開頂層集合",
            "Expand Collections",
            "コレクションを展開",
            "Развернуть коллекции",
            "컬렉션 펼치기",
        ),
        "折叠全部目录" => (
            "摺疊全部目錄",
            "Collapse All Folders",
            "すべて折りたたむ",
            "Свернуть все папки",
            "모든 폴더 접기",
        ),
        "保存请求" => (
            "儲存請求",
            "Save Request",
            "リクエストを保存",
            "Сохранить запрос",
            "요청 저장",
        ),
        "生成调用代码" => (
            "產生呼叫程式碼",
            "Generate Code",
            "コードを生成",
            "Генерация кода",
            "코드 생성",
        ),
        "格式化请求体" => (
            "格式化請求體",
            "Format Body",
            "ボディを整形",
            "Форматировать тело",
            "본문 정렬",
        ),
        "在响应中搜索" => (
            "在回應中搜尋",
            "Search in Response",
            "レスポンス内を検索",
            "Поиск в ответе",
            "응답 내 검색",
        ),
        "复制响应体" => (
            "複製回應體",
            "Copy Response Body",
            "レスポンスをコピー",
            "Копировать ответ",
            "응답 본문 복사",
        ),
        "最大化请求面板" => (
            "最大化請求面板",
            "Maximize Request Pane",
            "リクエスト領域を最大化",
            "Развернуть панель запроса",
            "요청 패널 최대화",
        ),
        "最大化响应面板" => (
            "最大化回應面板",
            "Maximize Response Pane",
            "レスポンス領域を最大化",
            "Развернуть панель ответа",
            "응답 패널 최대화",
        ),
        "恢复双栏视图" => (
            "恢復雙欄檢視",
            "Restore Split View",
            "分割表示に戻す",
            "Вернуть разделённый вид",
            "분할 보기 복원",
        ),
        "命令" => ("命令", "Commands", "コマンド", "Команды", "명령"),
        "网络: 系统代理" => (
            "網路: 系統代理",
            "Net: System Proxy",
            "通信: システムプロキシ",
            "Сеть: Системный прокси",
            "네트워크: 시스템 프록시",
        ),
        "网络: 直连" => (
            "網路: 直連",
            "Net: Direct",
            "通信: 直接接続",
            "Сеть: Напрямую",
            "네트워크: 직접 연결",
        ),
        "网络: 手动代理" => (
            "網路: 手動代理",
            "Net: Manual Proxy",
            "通信: 手動プロキシ",
            "Сеть: Ручной прокси",
            "네트워크: 수동 프록시",
        ),
        "正在执行请求..." => (
            "正在執行請求...",
            "Sending request...",
            "リクエスト送信中...",
            "Выполнение запроса...",
            "요청 전송 중...",
        ),
        "环境变量补全:" => (
            "環境變數補全:",
            "Env Autocomplete:",
            "環境変数補完:",
            "Автодополнение:",
            "환경 변수 자동완성:",
        ),
        "已打开标签页" => (
            "已開啟分頁",
            "Open Tabs",
            "開いているタブ",
            "Открытые вкладки",
            "열린 탭",
        ),
        "关闭其他" => (
            "關閉其他",
            "Close Others",
            "他を閉じる",
            "Закрыть остальные",
            "다른 탭 닫기",
        ),
        "关闭全部" => (
            "關閉全部",
            "Close All",
            "すべて閉じる",
            "Закрыть все",
            "모두 닫기",
        ),
        "关闭右侧标签" => (
            "關閉右側分頁",
            "Close Tabs to Right",
            "右側のタブを閉じる",
            "Закрыть вкладки справа",
            "오른쪽 탭 닫기",
        ),
        "重命名" => (
            "重新命名",
            "Rename",
            "名前を変更",
            "Переименовать",
            "이름 바꾸기",
        ),
        "复制请求" => ("複製請求", "Duplicate", "複製", "Дублировать", "복제"),
        "在侧边栏定位" => (
            "在側邊欄定位",
            "Reveal in Sidebar",
            "サイドバーで表示",
            "Показать в списке",
            "사이드바에서 찾기",
        ),
        "快捷动作" => (
            "快捷動作",
            "Quick Actions",
            "クイックアクション",
            "Быстрые действия",
            "빠른 작업",
        ),
        "快捷键一览" => (
            "快捷鍵一覽",
            "Keyboard Shortcuts",
            "キーボードショートカット",
            "Горячие клавиши",
            "단축키 목록",
        ),
        _ => return None,
    };

    Some(match loc {
        Locale::ZhTw => entry.0,
        Locale::En => entry.1,
        Locale::Ja => entry.2,
        Locale::Ru => entry.3,
        Locale::Ko => entry.4,
        Locale::ZhCn => return None,
    })
}

/// Translates common runtime toast messages across all 6 supported locales.
pub fn translate_toast(lang: &str, msg: &str) -> String {
    let loc = parse_locale(lang);
    if loc == Locale::ZhCn {
        return msg.to_string();
    }
    let mapped: Option<(&str, &str, &str, &str, &str)> = match msg {
        "已保存" => Some(("已儲存", "Saved", "保存しました", "Сохранено", "저장됨")),
        "已保存并关闭标签" => Some((
            "已儲存並關閉分頁",
            "Saved and closed tab",
            "保存してタブを閉じました",
            "Сохранено и вкладка закрыта",
            "저장 후 탭을 닫았습니다",
        )),
        "已复制响应体到剪贴板" => Some((
            "已複製回應體到剪貼簿",
            "Response body copied to clipboard",
            "レスポンスをクリップボードにコピーしました",
            "Тело ответа скопировано в буфер",
            "응답 본문이 클립보드에 복사되었습니다",
        )),
        "已复制插件参数 JSON" => Some((
            "已複製外掛參數 JSON",
            "Plugin params JSON copied",
            "プラグインパラメータ JSON をコピーしました",
            "JSON параметров плагина скопирован",
            "플러그인 파라미터 JSON이 복사되었습니다",
        )),
        "已复制 cURL 命令" => Some((
            "已複製 cURL 命令",
            "cURL command copied",
            "cURL コマンドをコピーしました",
            "Команда cURL скопирована",
            "cURL 명령이 복사되었습니다",
        )),
        "已复制选中内容" => Some((
            "已複製選取內容",
            "Selection copied",
            "選択範囲をコピーしました",
            "Выделение скопировано",
            "선택 영역이 복사되었습니다",
        )),
        "已格式化参数 JSON" => Some((
            "已格式化參數 JSON",
            "Params JSON formatted",
            "パラメータ JSON を整形しました",
            "JSON параметров отформатирован",
            "파라미터 JSON이 정렬되었습니다",
        )),
        "已展开顶层集合" => Some((
            "已展開頂層集合",
            "Expanded top-level collections",
            "トップレベルのコレクションを展開しました",
            "Верхние коллекции развёрнуты",
            "최상위 컬렉션을 펼쳤습니다",
        )),
        "已折叠全部目录" => Some((
            "已摺疊全部目錄",
            "Collapsed all folders",
            "すべてのフォルダを折りたたみました",
            "Все папки свёрнуты",
            "모든 폴더를 접었습니다",
        )),
        "已清空历史记录" => Some((
            "已清空歷史紀錄",
            "History cleared",
            "履歴をクリアしました",
            "История очищена",
            "기록이 삭제되었습니다",
        )),
        "已重命名接口" => Some((
            "已重新命名介面",
            "Request renamed",
            "リクエスト名を変更しました",
            "Запрос переименован",
            "요청 이름이 변경되었습니다",
        )),
        "已恢复刚关闭的标签页" => Some((
            "已復原剛關閉的分頁",
            "Reopened last closed tab",
            "閉じたタブを再表示しました",
            "Закрытая вкладка восстановлена",
            "닫힌 탭을 다시 열었습니다",
        )),
        "已开启截屏脱敏模式" => Some((
            "已開啟截圖脫敏模式",
            "Privacy mask enabled",
            "プライバシーマスクを有効にしました",
            "Режим скрытия данных включён",
            "프라이버시 마스킹 활성화됨",
        )),
        "已退出截屏脱敏模式" => Some((
            "已退出截圖脫敏模式",
            "Privacy mask disabled",
            "プライバシーマスクを無効にしました",
            "Режим скрытия данных выключен",
            "프라이버시 마스킹 비활성화됨",
        )),
        "已开启 W3C traceparent 链路追踪头自动注入" => Some((
            "已開啟 W3C traceparent 追蹤標頭自動注入",
            "W3C traceparent auto-injection enabled",
            "W3C traceparent 自動付与を有効にしました",
            "Автодобавление W3C traceparent включено",
            "W3C traceparent 자동 주입 활성화됨",
        )),
        "已关闭 traceparent 自动注入" => Some((
            "已關閉 traceparent 自動注入",
            "W3C traceparent auto-injection disabled",
            "W3C traceparent 自動付与を無効にしました",
            "Автодобавление traceparent выключено",
            "traceparent 자동 주입 비활성화됨",
        )),
        "已反转义嵌套 JSON" => Some((
            "已反轉義巢狀 JSON",
            "Unescaped nested JSON",
            "ネストされた JSON を展開しました",
            "Вложенный JSON разэкранирован",
            "중첩 JSON 이스케이프 해제됨",
        )),
        "已移除 JAR 依赖" => Some((
            "已移除 JAR 相依",
            "JAR dependency removed",
            "JAR 依存関係を削除しました",
            "Зависимость JAR удалена",
            "JAR 의존성이 제거되었습니다",
        )),
        "已移动节点" => Some((
            "已移動節點",
            "Item moved",
            "項目を移動しました",
            "Элемент перемещён",
            "항목이 이동되었습니다",
        )),
        "当前未打开任何接口" => Some((
            "目前未開啟任何介面",
            "No active request open",
            "開いているリクエストがありません",
            "Нет открытого запроса",
            "열린 요청이 없습니다",
        )),
        "已自动解析 cURL 并填充当前请求" => Some((
            "已自動解析 cURL 並填充目前請求",
            "Parsed cURL and populated request",
            "cURL を解析してリクエストに反映しました",
            "cURL распознан и заполнен",
            "cURL을 파싱하여 요청에 반영했습니다",
        )),
        "水印设置已应用" => Some((
            "浮水印設定已套用",
            "Watermark settings applied",
            "透かし設定を適用しました",
            "Настройки водяного знака применены",
            "워터마크 설정이 적용되었습니다",
        )),
        "已关闭水印" => Some((
            "已關閉浮水印",
            "Watermark disabled",
            "透かしをオフにしました",
            "Водяной знак отключён",
            "워터마크가 비활성화되었습니다",
        )),
        "已保存自定义水印样式插件" => Some((
            "已儲存自訂浮水印樣式外掛",
            "Custom watermark style plugin saved",
            "カスタム透かしプラグインを保存しました",
            "Плагин стиля водяного знака сохранён",
            "커스텀 워터마크 스타일 플러그인이 저장되었습니다",
        )),
        "已取消水印草稿更改" => Some((
            "已取消浮水印草稿變更",
            "Watermark draft changes discarded",
            "透かしの下書き変更を破棄しました",
            "Черновые изменения водяного знака отменены",
            "워터마크 초안 변경이 취소되었습니다",
        )),
        "已切换界面语言" => Some((
            "已切換介面語言",
            "Language updated",
            "表示言語を変更しました",
            "Язык интерфейса изменён",
            "표시 언어가 변경되었습니다",
        )),
        _ => None,
    };

    if let Some(t) = mapped {
        return match loc {
            Locale::ZhTw => t.0,
            Locale::En => t.1,
            Locale::Ja => t.2,
            Locale::Ru => t.3,
            Locale::Ko => t.4,
            Locale::ZhCn => msg,
        }
        .to_string();
    }
    msg.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supports_six_locales_and_legacy_zh() {
        assert_eq!(parse_locale("zh"), Locale::ZhCn);
        assert_eq!(parse_locale("zh-CN"), Locale::ZhCn);
        assert_eq!(parse_locale("zh-TW"), Locale::ZhTw);
        assert_eq!(parse_locale("en"), Locale::En);
        assert_eq!(parse_locale("ja"), Locale::Ja);
        assert_eq!(parse_locale("ru"), Locale::Ru);
        assert_eq!(parse_locale("ko"), Locale::Ko);
        assert_eq!(tr("ja", "外观", "Appearance"), "外観");
        assert_eq!(tr("ru", "外观", "Appearance"), "Внешний вид");
        assert_eq!(tr("zh-TW", "外观", "Appearance"), "外觀");
        assert_eq!(tr("ko", "外观", "Appearance"), "외관");
        assert_eq!(translate_toast("ja", "已保存"), "保存しました");
        assert_eq!(
            translate_toast("ru", "水印设置已应用"),
            "Настройки водяного знака применены"
        );
    }
}
