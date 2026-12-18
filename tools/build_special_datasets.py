#!/usr/bin/env python3
"""Build independent special evaluation suites for LNG v9.

Outputs special_dev.tsv and special_sealed.tsv in the required --out
directory.  The files use the same 9-column TSV format as eval_dev.tsv /
eval_sealed.tsv:

    split category length flags dir token expected context_before context_after

The suites are authored independently of the frozen main Tatoeba suites and
cover short words, context, technical protection, punctuation keys, Kazakh,
Latin transliteration, unknown words, mixed language, consecutive runs and
boundary/rapid-typing contexts.  Examples are partitioned deterministically
between dev and sealed so that no (category, dir, token, expected, before,
after) row is shared by the two files.  A fixed --seed controls deterministic
slot/carrier choices.

The builder reads the current engine lexicon hash tables from
crates/lng-core/src/data/ by default (repo-relative; override with --lex-dir)
to keep unknown-word and transliteration fixtures absent from the engine
lexicon.  If --exclude-informal is not given it tries <out>/informal_dev.tsv
and <out>/informal_sealed.tsv and gracefully ignores missing files.

Stdlib only.  Re-run from the repository root:
  python3 tools/build_special_datasets.py --out ../data/eval --seed 20261218
"""
import argparse
import random
import re
import struct
import sys
from collections import Counter
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_LEX_DIR = REPO_ROOT / "crates" / "lng-core" / "src" / "data"

# --- Physical US/English <-> Russian layout map (same constants as build_eval_datasets.py) ---
LATIN = "`qwertyuiop[]asdfghjkl;'zxcvbnm,."
SHIFTED = '~QWERTYUIOP{}ASDFGHJKL:"ZXCVBNM<>'
RUS = "ёйцукенгшщзхъфывапролджэячсмитьбю"
RUS_UP = "ЁЙЦУКЕНГШЩЗХЪФЫВАПРОЛДЖЭЯЧСМИТЬБЮ"

EN2RU = {}
RU2EN = {}
for _lo, _up, _rlo, _rup in zip(LATIN, SHIFTED, RUS, RUS_UP):
    EN2RU[_lo] = _rlo
    EN2RU[_up] = _rup
    RU2EN[_rlo] = _lo
    RU2EN[_rup] = _up
EN2RU["?"] = ","
RU2EN[","] = "?"

CYR_ALPHA = "А-Яа-яЁёӘәҒғҚқҢңӨөҰұҮүҺһІі"
EN_WORD = re.compile(r"[A-Za-z]+(?:'[A-Za-z]+)?")
RU_WORD = re.compile(rf"[{CYR_ALPHA}]+(?:-[{CYR_ALPHA}]+)?")
TOKEN_RE = re.compile(rf"[A-Za-z]+(?:'[A-Za-z]+)?|[{CYR_ALPHA}]+(?:-[{CYR_ALPHA}]+)?")
TRAILING = ".,!?"
MAX_CONTEXT = 200
MAX_AFTER = 30
PUNCT_KEYS = set("`[];',.<>{}:\"~")
QUOTE_CHARS = set('"\'«»()[]{}')
KAZAKH_SPECIAL = set("әғқңөұүһіӘҒҚҢӨҰҮҺІ")

FNV_OFFSET = 14695981039346656037
FNV_PRIME = 1099511628211
MASK64 = (1 << 64) - 1


def fnv1a64(text):
    h = FNV_OFFSET
    for byte in text.encode("utf-8"):
        h ^= byte
        h = (h * FNV_PRIME) & MASK64
    return h


def load_lex_hashes(path):
    """Load word hashes from an embedded LXL1 lexicon file."""
    path = Path(path)
    data = path.read_bytes()
    if len(data) < 12 or data[:4] != b"LXL1":
        raise ValueError(f"not an LXL1 lexicon: {path}")
    count = struct.unpack_from("<I", data, 4)[0]
    expected = 8 + 9 * count
    if len(data) != expected:
        raise ValueError(f"unexpected lexicon size for {path}: {len(data)} != {expected}")
    hashes = set(struct.unpack_from(f"<{count}Q", data, 8))
    return hashes


def in_lexicon(hashes, word):
    return fnv1a64(word.lower()) in hashes


def flip(text, table):
    out = []
    for ch in text:
        if ch not in table:
            return None
        out.append(table[ch])
    return "".join(out)


def flip_word(word, lang):
    """Return the wrong-layout spelling of an intended word.
    lang == 'en' -> typed on RU layout (Cyrillic token, dir ToEn)
    lang == 'ru' -> typed on EN layout (Latin token, dir ToRu)
    """
    return flip(word, EN2RU if lang == "en" else RU2EN)


def dir_valid(lang):
    return "ToRu" if lang == "en" else "ToEn"


def dir_wrong(lang):
    return "ToEn" if lang == "en" else "ToRu"


def word_lang(word):
    return "en" if word and word[0].isascii() else "ru"


def has_punctkeys(tok):
    return any(ch in PUNCT_KEYS for ch in tok)


def case_flags(word):
    flags = []
    if len(word) > 1 and word.isupper():
        flags.append("caps")
    elif word and word[0].isupper():
        flags.append("cap")
    return flags


def tokenize(text):
    """Yield dicts for words in text, matching build_eval_datasets conventions."""
    out = []
    for m in TOKEN_RE.finditer(text):
        word = m.group(0)
        if "-" in word:
            continue
        start = m.start()
        end = m.end()
        trailing = ""
        if end < len(text) and text[end] in TRAILING:
            trailing = text[end]
            end += 1
        out.append({"start": start, "end": end, "word": word, "trailing": trailing})
    return out


def clean_context(s):
    return s.replace("\t", " ").replace("\n", " ").replace("\r", " ")


def split_disjoint(items):
    """Stable even/odd partition; unique input order is preserved per half."""
    seen = set()
    uniq = []
    for x in items:
        key = x.lower() if isinstance(x, str) else x
        if key in seen:
            continue
        seen.add(key)
        uniq.append(x)
    return uniq[0::2], uniq[1::2]


def block_lines(block):
    return [line.strip() for line in block.strip().splitlines() if line.strip()]


class SuiteBuilder:
    def __init__(self, split, exclude_keys=None):
        self.split = split
        self.rows = []
        self.counts = Counter()
        self.seen = set()
        self.exclude_keys = exclude_keys or set()
        self.filtered = Counter()

    def emit(self, category, length, flags, dir_, token, expected, before, after):
        token = clean_context(token)
        expected = clean_context(expected)
        before = clean_context(before)
        after = clean_context(after)
        before = before[-MAX_CONTEXT:]
        after = after[:MAX_AFTER]
        if not token or not expected:
            raise ValueError(f"empty token/expected in {category}")
        if any("\t" in x or "\n" in x or "\r" in x for x in (category, token, expected, before, after)):
            raise ValueError(f"bad control character in {category}")
        if dir_ not in ("ToRu", "ToEn"):
            raise ValueError(f"bad dir {dir_}")
        if isinstance(length, int):
            length = str(length)
        if not str(length).isdigit() or int(length) < 0:
            raise ValueError(f"bad length {length}")
        if isinstance(flags, str):
            flag_list = [f for f in flags.split(",") if f and f != "none"]
        else:
            flag_list = [f for f in flags if f and f != "none"]
        out_flags = []
        for f in flag_list:
            if f not in out_flags:
                out_flags.append(f)
        flags_s = ",".join(out_flags) if out_flags else "none"
        for f in out_flags:
            if not re.fullmatch(r"[a-z0-9_]+", f):
                raise ValueError(f"bad flag {f!r} in {category}")
        if not re.fullmatch(r"[a-z][a-z0-9_]*", category):
            raise ValueError(f"bad category {category!r}")
        if (dir_, token, expected, before, after) in self.exclude_keys:
            self.filtered[category] += 1
            return False
        key = (category, dir_, token, expected, before, after)
        if key in self.seen:
            return False
        self.seen.add(key)
        row = (self.split, category, str(length), flags_s, dir_, token, expected, before, after)
        self.rows.append(row)
        self.counts[category] += 1
        return True

    def add_variant_rows(self, text, tokens, typed_text, new_positions, flip_indices,
                         category, tag_flags, emit_indices=None, length_fn=None):
        """Emit rows for tokens of a (possibly modified) sentence.

        tag_flags is a function(idx, flipped) -> list[str] of extra flags.
        """
        for i, t in enumerate(tokens):
            if emit_indices is not None and i not in emit_indices:
                continue
            lang = word_lang(t["word"])
            flipped = i in flip_indices
            typed_core = flip_word(t["word"], lang) if flipped else t["word"]
            if typed_core is None:
                continue
            token = typed_core + t["trailing"]
            expected = t["word"] + t["trailing"]
            dir_ = dir_wrong(lang) if flipped else dir_valid(lang)
            ns, ne = new_positions[i]
            before = typed_text[:ns]
            after = typed_text[ne:]
            flags = []
            flags.append("wrong" if flipped else "valid")
            flags.extend(tag_flags(i, flipped))
            flags.extend(case_flags(t["word"]))
            if flipped and has_punctkeys(typed_core):
                flags.append("punctkeys")
            if t["trailing"]:
                flags.append("trailing_punct")
            if is_quoted_adjacent(typed_text, ns, ne):
                flags.append("quoted")
            if any(ord(c) >= 0x1F000 for c in text):
                flags.append("emoji_ctx")
            if ":)" in text or ":-)" in text:
                flags.append("emoticon_ctx")
            length = length_fn(t["word"]) if length_fn else len(t["word"])
            self.emit(category, length, flags, dir_, token, expected, before, after)


def is_quoted_adjacent(text, start, end):
    if start > 0 and text[start - 1] in QUOTE_CHARS:
        return True
    if end < len(text) and text[end] in QUOTE_CHARS:
        return True
    return False


def make_modified(text, tokens, flip_indices):
    """Replace the core of selected tokens with their wrong-layout spelling.
    Returns (new_text, positions dict idx -> (new_start, new_end))."""
    parts = []
    cursor = 0
    new_pos = {}
    for i, t in enumerate(tokens):
        seg = text[cursor:t["start"]]
        parts.append(seg)
        core = t["word"]
        if i in flip_indices:
            f = flip_word(core, word_lang(core))
            if f is None:
                raise ValueError(f"cannot flip {core!r}")
            core = f
        start_new = sum(len(p) for p in parts)
        parts.append(core)
        parts.append(t["trailing"])
        end_new = start_new + len(core) + len(t["trailing"])
        new_pos[i] = (start_new, end_new)
        cursor = t["end"]
    parts.append(text[cursor:])
    return "".join(parts), new_pos


# ============================================================================
# Content pools
# ============================================================================

COMMON_DEV_EN = block_lines(r"""
Hey, are we still on for lunch today?
Good morning! I'll be there in ten minutes.
Can you send me the report before 5 pm?
Thanks a lot, that really helped me :)
Sorry I missed your call — I was in a meeting.
Let's grab coffee tomorrow around 10.
Did you see the latest update? It looks great!
I'm running late, please start without me.
No worries, take your time.
Could you double-check the numbers in the spreadsheet?
Our team meeting moved to Thursday at 2.
Happy birthday! Hope you have an amazing day 🎉
See you at the station at 6:30.
I'll call you when I get home.
Please don't forget to bring the charger.
That sounds like a good plan to me.
We need to finish this task by Friday.
Are you free this weekend?
I think it's going to rain later.
Let me know if you need any help.
Just got your message, replying now.
Where should we meet for dinner?
The client loved the new design!
Can we reschedule to next week?
I've already sent the invoice by email.
Wow, that was faster than I expected.
Okay, talk to you soon!
Please review the pull request when you can.
My flight lands at 8 tomorrow morning.
Do you want tea or coffee?
He said, "I'll be back in five minutes."
She wrote: 'Don't wait for me!'
It's 3:45 already, we should go.
Thanks for the update — looks good to me.
Let's meet at the cafe near the office.
I stayed up too late last night.
Could you send the file again, please?
We're almost done with the project.
Have a safe trip and text me when you arrive!
Haha, that meme is hilarious 😂
""")

COMMON_DEV_RU = block_lines(r"""
Привет, мы ещё встречаемся сегодня?
Доброе утро! Буду через десять минут.
Можешь отправить отчёт до пяти?
Спасибо большое, ты очень помог :)
Извини, пропустил звонок — был на совещании.
Давай выпьем кофе завтра около десяти.
Ты видел последнее обновление? Выглядит отлично!
Я опаздываю, начинайте без меня.
Ничего страшного, не спеши.
Проверь, пожалуйста, цифры в таблице.
Наша встреча переносится на четверг в два часа.
С днём рождения! Желаю отличного настроения 🎉
Встретимся на вокзале в шесть тридцать.
Позвоню тебе, когда доберусь домой.
Не забудь взять зарядку.
Мне кажется, это хороший план.
Надо закончить эту задачу до пятницы.
Ты свободен на выходных?
Кажется, вечером будет дождь.
Дай знать, если нужна помощь.
Только что увидел сообщение, отвечаю.
Где встретимся поужинать?
Клиенту очень понравился новый дизайн!
Можно перенести на следующую неделю?
Я уже отправил счёт по почте.
Ух ты, это получилось быстрее, чем я думал.
Хорошо, скоро созвонимся!
Посмотри, пожалуйста, задачу на проверку, когда сможешь.
Мой самолёт прилетает завтра в восемь утра.
Ты будешь чай или кофе?
Он сказал: «Я вернусь через пять минут».
Она написала: «Не жди меня!»
Уже без четверти четыре, нам пора идти.
Спасибо за новости — всё выглядит хорошо.
Давай встретимся в кафе рядом с офисом.
Вчера я слишком поздно лёг спать.
Можешь отправить файл ещё раз, пожалуйста?
Мы почти закончили проект.
Счастливого пути, напиши, когда приедешь!
Ого, этот мем очень смешной 😂
""")

COMMON_SEALED_EN = block_lines(r"""
Hi! How was your weekend?
Morning, can we move standup to 10:30?
I just pushed the fix to the main branch.
Could you share the meeting notes with me?
No problem, I'll take care of it.
Let's order pizza for dinner tonight.
Did the package arrive this morning?
I'm stuck on this bug, can you take a look?
Sure, send me the error message.
We should book the tickets before prices go up.
The train leaves at 7:15 from platform 3.
Congratulations on the new job!
I'll be working from home tomorrow.
Please remember to lock the door.
That movie was much better than I expected.
Do we have everything ready for the demo?
Almost — just checking the slides now.
Can you pick up some milk on your way back?
My phone battery is almost dead.
Let's take a short break in five minutes.
She said she would join us later.
I can't believe it's already December!
He asked, "Where did you put the keys?"
She replied: 'It's on the kitchen table.'
The weather is lovely today, isn't it?
We're planning a trip to the mountains next month.
Thanks for reminding me about the deadline.
I already booked the restaurant for eight.
Could you lower the volume a bit?
What time does the store close?
It closes at nine on weekdays.
I'll send you the link in a minute.
Great job on the presentation today! 🎉
Let's catch up over lunch next week.
Sorry for the late reply, it's been a busy day.
No need to apologize, everything is fine. :)
Watch out, the floor is wet!
Can I borrow your pen for a second?
Of course, here you go.
Good night, sleep well!
""")

COMMON_SEALED_RU = block_lines(r"""
Привет! Как прошли выходные?
Доброе утро, можно перенести планёрку на десять тридцать?
Я только что отправил исправление в основную ветку.
Можешь поделиться заметками со встречи?
Без проблем, я всё сделаю.
Давай закажем пиццу на ужин сегодня.
Посылка пришла сегодня утром?
Я застрял на этой ошибке, можешь посмотреть?
Конечно, пришли текст ошибки.
Надо купить билеты, пока цены не выросли.
Поезд отправляется в семь пятнадцать с третьего пути.
Поздравляю с новой работой!
Завтра я буду работать из дома.
Не забудь закрыть дверь на ключ.
Фильм оказался гораздо лучше, чем я ожидал.
У нас всё готово к демонстрации?
Почти — сейчас проверяю слайды.
Купи, пожалуйста, молоко по дороге домой.
У меня почти разрядился телефон.
Давай сделаем короткий перерыв через пять минут.
Она сказала, что присоединится позже.
Не верится, что уже декабрь!
Он спросил: «Куда ты положил ключи?»
Она ответила: «Они на кухонном столе».
Сегодня прекрасная погода, правда?
Мы планируем поездку в горы в следующем месяце.
Спасибо, что напомнил про срок сдачи.
Я уже забронировал ресторан на восемь.
Можешь сделать звук потише?
Во сколько закрывается магазин?
В будни он закрывается в девять.
Я пришлю тебе ссылку через минуту.
Отличная презентация сегодня! 🎉
Давай пообедаем вместе на следующей неделе.
Извини за поздний ответ, день был очень загруженный.
Не нужно извиняться, всё в порядке. :)
Осторожно, пол мокрый!
Можно взять твою ручку на секунду?
Конечно, держи.
Спокойной ночи, сладких снов!
""")

SHORT_WORDS_RU = """
да нет как что я мы ты он ну не на по за то это вы она они но а и в с к у о же ли бы вот так там тут где кто чем тем все всё уже ещё еще раз два три сам сама сами мой моя мои твой наш ваш его ее её их мне тебя меня нас вас им ей них был была были было есть буду хочу вижу иди иду идём идешь здесь сейчас потом зачем когда куда очень ладно пока окей ага угу эх ах ох ой ай даже если или либо снова опять сразу вдруг почти совсем много мало лучше хуже самый день ночь утро вечер год час дом двор лес сад море река озеро небо луна дождь снег ветер тепло вода еда чай кофе хлеб сыр суп каша мясо рыба фрукт овощ стол стул окно дверь ключ книга ручка карта город улица метро поезд билет школа урок класс слово текст язык речь мысль идея план дело время жизнь люди друг семья мама папа брат сын дочь дети кот пёс птица трава лист камень огонь свет тень звук шум смех слёзы грусть сила воля дух рука нога глаз нос рот ухо лицо тело голова спина палец ответ совет
""".split()

SHORT_WORDS_EN = """
a i am an as at be by do go he if in is it me my no of oh on or so to up us we hi ok yo ha eh hmm ooh wow hey lol bye yes yet you was ago all and any are arm art ask bad bag bar bed big bit boy bro bud bug bus but buy can cap car cat cod cop cry cup cut dad day did die dig dog dry due eat egg end era eve eye fan far fat few fit fix fly for fox fun gas get god got guy gym had has hat her him his hit hot how hub hug ice ill its jam job joy key kid law lay let lid lie lip log lot low mad man map may men met mix mom mud nap net new nod nor not now nut off oil old one our out own pad pan pay pen pet pie pig pin pop pot put ran rat raw ray red rid row run sad sat saw say sea see set she shy sin sir sit six sky son sun tag tan tap tax tea ten the tie tin tip toe ton too top toy try two use van via war way wet who why win wit won zip zoo able also area army away baby back ball band bank base bath bear beat been beer bell belt best bike bill bird blue boat body bone book born boss both bowl busy cake call calm came card care case cash cast chat chef city clay club clue coat code cold come cook cool copy core cost crew crop crow cute dark data date dawn dead deal dear debt deep deny desk dial diet dirt dish disk dock does done door dose down draw drew drop drug drum dual duck dust duty each earn ease east easy edge edit else emit epic even ever evil exam exit face fact fail fair fall fame fast fate fear feed feel file fill film find fine fire firm fish five flag flat flow food foot form four free from fuel full fund gain game gate gave gear gift girl give glad goal gold golf gone good gray grew grow gulf hair half hall hand hang hard harm hate have head hear heat held hell help hide high hill hire hold hole holy home hope host hour huge hung hunt hurt idea inch into iron item join joke jump june july just keep kept kick kill kind king knee knew knot know lack lady laid lake land lane last late lawn lead leaf lean leap left lend less life lift like limb line link lion list live load loan lock long look loop lord lose loss lost loud love luck made mail main make male many mark mass mate maze meal mean meat meet melt menu mere mess mild mile milk mind mine mint miss mist mode mood moon more most move much must myth nail name navy near neat neck need news next nice nine node none noon norm nose note noun obey okay once only onto open oral oven over pace pack page paid pain pair pale palm park part pass past path peak peer pick pile pine pink pipe plan play plot plug plus poem poet pole poll pond pool poor port pose post pour pray prey pull pure push race rage raid rail rain rank rare rate read real rear rely rent rest rice rich ride ring rise risk road rock role roll roof room root rope rose rule rush safe sail sake sale salt same sand save scan seal seat seed seek seem seen self sell send sent shed ship shoe shop shot show shut sick side sign silk sink site size skin slip slow snap snow soak soap soft soil sold sole some song soon sore sort soul soup span spin spot star stay stem step stir stop such suit sure swim tail take tale talk tall tank tape task team tear tell tend tent term test text than that them then they thin this thus tide tile till time tiny tire told toll tone took tool tops tour town trap tray tree trip true tube tune turn twin type unit upon urge used user vary vast very vest view vine void vote wage wake walk wall want ward warm warn wash wave weak wear week well went were west what when whom wide wife wild will wind wine wing wire wise wish with woke wolf wood wool word wore work wrap yard yeah year yell your zero zone zoom about above after again agree ahead allow alone along among apple apply arena argue arise aside asset audio avoid award aware badly baker beach began begin begun being below bench birth black blame blind block blood board boost bound brain brand bread break brief bring broad broke brown build built buyer cable carry catch cause chain chair chart chase cheap check chest chief child chose civil claim class clean clear click climb clock close cloud coach coast could count court cover craft crash cream crime cross crowd crown curve cycle daily dance dated dealt death debut delay depth doing doubt dozen draft drama drawn dream dress drill drink drive drove dying eager early earth eight elite empty enemy enjoy enter entry equal error event every exact exist extra faith false fault fiber field fifth fifty fight final first fixed flash fleet floor fluid focus force forth forty forum found frame frank fraud fresh front fruit fully funny giant given glass globe going grace grade grand grant grass great green gross group grown guard guess guest guide happy heart heavy hence horse hotel house human ideal image index inner input issue joint judge known label large laser later laugh layer learn lease least leave legal level light limit links lives local logic loose lower lucky lunch lying magic major maker march match maybe mayor meant media metal might minor minus mixed model money month moral motor mount mouse mouth movie music needs never newly night noise north noted novel nurse occur ocean offer often order other ought paint panel paper party peace phase phone photo piece pilot pitch place plain plane plant plate point pound power press price pride prime print prior prize proof proud prove queen quick quiet quite radio raise range rapid ratio reach ready refer right rival river robin rough round route royal rural scale scene scope score sense serve seven shall shape share sharp sheet shelf shell shift shirt shock shoot short shown sight since sixth sixty sized skill sleep slide small smart smile smoke solid solve sorry sound south space spare speak speed spend spent split spoke sport staff stage stake stand start state steam steel stick still stock stone stood store storm story strip stuck study stuff style sugar suite super sweet table taken taste taxes teach teeth thank theft their theme there these thick thing think third those three threw throw tight times tired title today topic total touch tough tower track trade train treat trend trial tried tries truck truly trust truth twice under union unity until upper upset urban usage usual valid value video virus visit vital voice waste watch water wheel where which while white whole whose woman women world worry worse worst worth would wound write wrong wrote yield young youth
""".split()

# Technical tokens by subcategory.
TECH = {
    "identifiers": [
        "maxRetries", "user_id", "parseConfig", "is_visible", "HTTP_PORT", "getUserName",
        "myVariable", "foo_bar", "__init__", "node_modules", "camelCase", "snake_case",
        "kebab-case", "PascalCase", "ENV_VAR", "feature_flag", "request_id", "authToken",
        "configPath", "databaseUrl", "ghbdtn", "Ghbdtn_var", "MAX_RETRIES", "API_KEY",
        "DB_HOST", "DEBUG", "ENABLE_CACHE", "USE_SSL", "timeout_ms", "maxConnections",
        "retryCount", "userName", "userId", "isReady", "hasError", "onClick",
        "handleSubmit", "fetchData", "renderApp", "parseJSON", "readFile", "writeFile",
        "initApp", "mainLoop", "testCase", "data_list", "items_count", "page_size",
        "sort_key", "search_query", "access_token", "refresh_token", "client_id",
        "redirect_uri", "session_id", "csrf_token", "public_key", "private_key",
    ],
    "paths": [
        "src/main.rs", "crates/lng-core/src/lib.rs", "tools/build_eval_datasets.py",
        "README.md", "Cargo.toml", "package.json", "Dockerfile", "Makefile",
        "/usr/local/bin/python3", "/etc/nginx/nginx.conf", "~/.config/nvim/init.lua",
        r"C:\Users\dev\project\main.rs", "src/components/Header.tsx", "api/v1/users",
        "static/css/style.css", "data/train.tsv", "logs/app.log", "tests/test_api.py",
        "docs/benchmarks/methodology.md", "../shared/config.yaml", "dist/bundle.js",
        "assets/logo.svg", "scripts/deploy.sh", "migrations/001_init.sql",
    ],
    "commands": [
        "git", "cargo", "npm", "pnpm", "yarn", "pip", "docker", "kubectl", "make",
        "cmake", "gcc", "clang", "rustc", "python3", "node", "deno", "curl", "wget",
        "ssh", "scp", "rsync", "grep", "sed", "awk", "find", "chmod", "chown", "tar",
        "zip", "unzip", "jq", "ffmpeg", "pytest", "eslint", "prettier", "webpack",
        "vite", "nginx", "systemctl", "journalctl", "psql", "redis-cli", "mongo",
        "terraform", "ansible", "helm", "minikube", "podman", "vagrant", "tmux",
        "vim", "emacs", "sudo", "apt", "brew", "pacman",
    ],
    "urls": [
        "https://example.com", "http://localhost:8080", "https://github.com/rust-lang/rust",
        "https://docs.rs/serde/latest/serde/", "https://www.rust-lang.org",
        "https://news.ycombinator.com", "https://stackoverflow.com/questions/12345",
        "https://en.wikipedia.org/wiki/Rust", "https://www.tatoeba.org/en/downloads",
        "https://creativecommons.org/publicdomain/zero/1.0/",
        "ftp://files.example.org/pub/archive.tar.gz", "www.wikipedia.org",
        "example.com/path/to/page?x=1&y=2", "localhost:3000", "127.0.0.1:8080",
    ],
    "emails": [
        "user@example.com", "support@example.com", "dev.team@company.org",
        "admin@localhost", "contact@rust-lang.org", "first.last+tag@example.co.uk",
        "no-reply@service.io", "team-lead@project.dev",
    ],
    "usernames": [
        "@opencode", "@rustlang", "@username", "@dev_team", "@john_doe",
        "@admin2026", "#rustlang", "#devops", "#buildinpublic", "john.doe",
        "alice_w", "bob_99", "user_123", "dev-team", "@support",
    ],
    "acronyms": [
        "API", "URL", "HTTP", "HTTPS", "JSON", "YAML", "HTML", "CSS", "SQL", "CLI",
        "GUI", "SDK", "IDE", "CPU", "GPU", "RAM", "SSD", "USB", "PDF", "PNG", "JPEG",
        "GIF", "SVG", "XML", "CSV", "UTF-8", "ASCII", "OAuth", "JWT", "CORS", "REST",
        "GraphQL", "gRPC", "WebSocket", "CI/CD", "README", "TODO", "FIXME", "EOF",
        "NULL", "UTF-16", "TCP/IP", "DNS", "SSH", "TLS", "SSL", "UUID", "MD5",
        "SHA256", "AES", "RSA", "OWASP", "CRUD", "MVC", "SPA", "PWA", "DOM", "BOM",
        "CDN", "TTL", "QPS", "RPS", "SLA", "SLO", "KPI", "ROI", "FAQ", "FYI",
        "ASAP", "ETA", "EOD", "WFH", "OOO", "PTO",
    ],
    "products": [
        "Docker", "Kubernetes", "GitHub", "GitLab", "StackOverflow", "PostgreSQL",
        "MySQL", "SQLite", "Redis", "MongoDB", "Elasticsearch", "Kafka", "RabbitMQ",
        "Nginx", "Linux", "Ubuntu", "Debian", "Windows", "macOS", "Android", "iOS",
        "Chrome", "Firefox", "Safari", "Slack", "Discord", "Telegram", "WhatsApp",
        "Zoom", "Figma", "Notion", "Jira", "Trello", "VSCode", "IntelliJ", "PyCharm",
        "Xcode", "React", "Vue", "Angular", "Svelte", "Next.js", "Django", "Flask",
        "FastAPI", "PyTorch", "TensorFlow", "NumPy", "Pandas", "OpenAI", "Claude",
        "ChatGPT", "Gemini", "Rust", "Python", "JavaScript", "TypeScript", "Java",
        "Kotlin", "Swift", "Ruby", "PHP", "CSharp", "Cpp", "Tauri", "Electron",
        "Vite", "Webpack", "Cargo", "Git",
    ],
    "russian_tech": [
        "ФИО", "ИНН", "ОГРН", "СНИЛС", "ООО", "АО", "ИП", "ГОСТ", "ТУ", "ЕГЭ",
        "ОГЭ", "ВУЗ", "НИИ", "КБ", "ПК", "ОС", "БД", "СУБД", "ПО", "ИБ", "ИТ",
        "ПВО", "МЧС", "МВД", "ФСБ", "ЦБ", "ВТБ", "ТАСС", "РИА", "НТВ",
        "ВКонтакте", "Госуслуги", "Сбербанк", "Тинькофф", "Яндекс", "Озон",
        "Авито", "МТС", "Билайн", "Мегафон", "Ростелеком", "РЖД", "Аэрофлот",
        "Лукойл", "Газпром", "Росатом", "Сколково", "переменная", "функция",
        "массив", "объект", "интерфейс", "сервер", "клиент", "запрос", "ответ",
        "ошибка", "сборка", "релиз", "репозиторий", "коммит", "ветка",
        "тестирование", "развёртывание", "конфигурация", "документация",
        "зависимость", "библиотека", "модуль", "класс", "метод", "свойство",
        "событие", "обработчик", "маршрутизатор", "хранилище", "кэш", "очередь",
        "поток", "процесс", "память", "диск", "сеть", "протокол", "адрес", "порт",
        "домен", "сертификат", "шифрование", "авторизация", "аутентификация",
        "валидация", "миграция", "мониторинг", "логирование", "метрика", "алерт",
        "дашборд", "инцидент", "дежурство", "поддержка", "релиз-кандидат",
    ],
}

CAP_RU_CORE = ["спасибо", "люблю", "хорошо", "это", "ещё", "объём", "подъезд", "компьютер"]
CAP_RU_POOL = """
привет пока извини сегодня завтра вчера сейчас конечно молоко собака кошка книга работа школа город страна семья друзья музыка погода утро вечер ночь время деньги телефон интернет письмо сообщение вопрос ответ помощь встреча проект задача команда офис кофе чай обед ужин завтрак дорога машина поезд самолёт билет отпуск праздник подарок счастье здоровье любовь надежда мечта цель план идея новость история фильм песня игра спорт прогулка разговор звонок файл ссылка таблица отчёт клиент менеджер коллега начальник разработчик сервер программа система данные память экран клавиатура мышь дверь окно ключ стол стул комната кухня улица магазин кафе ресторан вокзал аэропорт
""".split()
CAP_EN_POOL = """
hello thanks love good this morning evening computer keyboard please sorry today tomorrow yesterday meeting project report message email coffee dinner lunch weekend family friend work school office city country weather music movie book phone money time dream plan idea news story game sport walk call file link table client manager colleague server program system data memory screen mouse door window key chair room kitchen street shop cafe station airport birthday holiday gift health happiness hope goal question answer help letter weekend ticket train plane road car house
""".split()

KAZAKH_CORE = ["сәлем", "қазақ", "рахмет", "әлем", "кітап", "мектеп"]
KAZAKH_WORDS = """
сәлем сәлеметсіз қазақ қазақстан рахмет әлем кітап мектеп бала балалар ана әке аға апа іні қарындаш дәптер мұғалім оқушы студент дос досым жол қала ауыл үй су нан шай сүт ет алма жеміс гүл ағаш тау өзен көл теңіз күн ай жұлдыз аспан жер жел жаңбыр қар жаз күз қыс көктем таң кеш түн бүгін ертең кеше қазір жақсы жаман үлкен кішкентай жаңа ескі жылдам баяу ыстық суық тәтті ащы ұзын қысқа биік аласа кең тар ақ қара қызыл көк жасыл сары қоңыр сұр қыз ұл әйел еркек адам халық ел отан туған тіл сөз әңгіме өлең ән күй би ойын доп кітапхана дәрігер мейірбике сатушы жүргізуші аспазшы полиция әскер зауыт дүкен базар пошта банк аурухана университет сабақ емтихан тапсырма сұрақ жауап мысал ереже қате дұрыс бұрыс оңай қиын маңызды қызық әдемі әкем анам бауырым ұстаз шәкірт білім ғылым техника телефон поезд ұшақ көлік велосипед көше пәтер терезе есік орындық үстел төсек шам сағат ақша теңге баға сыйлық мереке той құтты қош келдіңіз сау болыңыз кешіріңіз өтінемін қалай қалың қалайсың жақсымын бақыт қуаныш мейірім достық отбасы ата әже немере жиен туыс көрші аудан облыс өңір шөл дала орман тоғай бұлақ сарқырама таулар жота шың асу көпір бекет вокзал айлақ әуежай билет жолаушы жүк кеме қайық желкен балық құс қыран бүркіт түлкі қасқыр аю қоян түйе жылқы сиыр қой ешкі мысық ит тышқан барыс жолбарыс арыстан піл маймыл киік бөкен қарлығаш торғай кептер тауық әтеш үйрек қаз құрбақа жылан кесіртке тасбақа өрмекші ара көбелек құмырсқа шегіртке раушан қызғалдақ бәйшешек
""".split()

KAZAKH_SENTENCES_DEV = block_lines(r"""
Сәлем, қалың қалай?
Рахмет, жақсымын.
Бүгін ауа райы жылы.
Мектеп жақын жерде орналасқан.
Мен кітап оқығанды жақсы көремін.
Ол қазақ тілін үйренеді.
Біз ертең қалаға барамыз.
Сен қайда тұрасың?
Менің атым Алия.
Бұл менің досым.
Таңғы ас дайын ба?
Жол сақ болыңыз!
Кеш жарық!
Жаңа жыл құтты болсын!
Сабақ сегізде басталады.
Оқушылар мектепке келді.
Мұғалім сұрақ қойды.
Балалар ойын ойнап жатыр.
Анам шай қайнатты.
Әкем жұмысына кетті.
Күн суық, жылы киін.
Қала үлкен және әдемі.
Менің кітабым үстелде жатыр.
Оның телефоны жаңа.
""")
KAZAKH_SENTENCES_SEALED = block_lines(r"""
Сәлеметсіз бе, қалыңыз қалай?
Жақсы, рахмет.
Бүгін мен мектепке барамын.
Ауа райы бүгін салқын.
Біздің отбасымыз үлкен.
Ол қазақша жақсы сөйлейді.
Мен кітапханада отырмын.
Сен қай тілде сөйлейсің?
Менің атым Данияр.
Бұл біздің үйіміз.
Түскі асқа не бар?
Жолда абай болыңыз!
Қайырлы таң!
Туған күнің құтты болсын!
Сабақ тоғызда басталады.
Оқушылар кітап оқып отыр.
Мұғалім тақтаға жазды.
Балалар саябаққа барды.
Әжесі бәліш пісірді.
Атасы бақшада жұмыс істеді.
Біз демалыста тауға барамыз.
Жазда күн ыстық болады.
Қыста қар жауады.
Менің досым музыка тыңдайды.
""")

# Latin transliterations of Russian verified absent from the engine EN lexicon
# and whose physical EN->RU flip is not a Russian lexicon word.
TRANSLIT_TOKENS = """
avtobus blagodaryu blizko bolshe budem budesh budet budete budu budut bumaga bystro chasto chay chto daleko davai davay dazhe dela delo deneg derevo deti dnem dobriy dobroe dobrogo dobroy dobryy doch dogovorilis doma doroga druzya dumaem dumaesh dumaet dumaete dumayu dumayut dver eda eshe eta eto etot frukt glaz goda golova gorod grust hleb hochesh hochet hochu holodno horoshego horosho huzhe ideya igra ikh imenno inogda interesno istoriya izvini izvinite kak kamen karta kasha kazhdaya kazhdoe kazhdyy khorosho klass klyuch kniga kofe kogda komanda konechna konechno kot krasivo kuda ladno legko leto litso lublu luchshe lyublyu lyubov lyudi magazin malo mashina mechta medlenno menshe menya minutku mne mnogo mogu mojet mozhesh mozhet mozhno myaso mysl nadezhda nam nas navernoe nazad nelzya nichego nigde nikak nikogda nikto nikuda niz nochi nochyu noga normalno nos novogo novost obed obyazatelno ochen ofis ogon okno ona oni opyat osen ostavaysya ostavaytes otlichno otvet ovosh palets pes pesnya pismo pochemu podarok podozhdi poezd pogoda pojaluysta poka pomosh ponyatno poshli potom potomu poydem pozhaluysta prazdnik prazdnikom prekrasno privet privetik privetstvuyu proekt progulka prosti prostite pryamo ptitsa rabota radost razgovor rech redko rozhdeniya ruchka ruka ryba samolyot schastlivogo schastye segodnya seichas sekundu semya serdtse sestra sevodnya seychas shkola shum sila skoro skuchno sleva slezy slovo smeh snova sobaka soobshenie sovsem spasibo spina spokoynoy sprava sps stol strana stul svet syn syr tak tebe tebya tekst telo teplo tochno tolko trava trudno tsel tsvetok tut ucheba udalnogo uho ulitsa universitet urok utro utrom uzhe uzhin vam vas vchera vecher vecherom verh verno veroyatno veselo vesna voda volya vopros vot vozmozhno vpered vremya vse vsegda vstrecha vy vyhodnoy vyhodnymi yasno yazyk yego yemu yey yeye za zadacha zamechatelno zavtra zavtrak zdes zdorovye zdravstvuy zhizn zima znaem znaesh znaet znaete znayu znayut zvonok zvuk
""".split()

# Rare/unseen but valid English words/names/technical terms verified absent
# from the engine lexicon (hash-checked at curation time).
UNKNOWN_EN = """
actix Aiden algorithmically Amina Ananya ansible anteater Anya aphelion argocd armadillo artichoke arugula asynchronously avro axolotl azimuth backoff barracuda bathymetry bitmask borrowck buildkite bytecode Camila capnproto capybara cardamom cartography chinchilla chondrite chunking cilium cinematographer circleci clementine clickhouse codepoint concurrent concurrently conda coroutine cryptographically cymbal declaratively deduplication demography denormalization deterministically duckdb dulcimer ebullient ecliptic elasticsearch endian endianness entomology eslint Ethan eventloop extensibility failover fastapi fjord flake8 Freja geyser gossamer grafana grapheme greenlet haproxy Haruto herpetology homebrew ichthyology idempotently imperatively incrementally influxdb Ingrid initialization internationalization interoperability istio iteratively jenkins kafka kaleidoscope kazoo kingfisher Kofi kubectl kumquat Kwame Leila lemmatization lemur lexicographer Liam limerence linkerd localization longpolling maintainability marimba marmot Mateo meerkat mellifluous memcached meteorology microarchitecture microbenchmark microservice Misha mocha monorepo msgpack mycology mypy Nadia narwhal nectarine neo4j nephology Nia nimbus obfuscate observability obsidian oceanography opcode openapi openstack orchestrator ornithology pagination paleontology pangolin panpipe parallax parquet partitioning penumbra perihelion perspicacious petrichor pipenv polars portability prefetching Priya probabilistically protobuf puppeteer pylint pyright pytest qemu quasar quixotic quokka rabbitmq recursively redwood refactorable reimplementable replication reproducibility Rohan ruff rustacean rutabaga saltstack scalability scallion seismology selenium sequentially sequoia serde serialization serverless shallot sharding sitar sonarqube sonorous Soren spinnaker Sven swagger synchronization synchronously Tariq tekton testability timescale timpani tokenization traceability traefik travis trunkbased typographer typography unittest virtualbox vitest vmware volcanology wallaby wasmtime watercress wombat Zainab Zara zenithal zephyr zeromq
""".split()

UNKNOWN_RU = """
Абай авторизация Агафья акведук Аксинья Аксу Актау Актюбинск альбатрос Анадырь Анисья Аркалык Арыс астрофизика Атбасар аутентификация Аягоз Байконыр Балхаш бальзамирование батиметрия Бийск биофизика биохимия бирюзовый блокчейн броненосец Бурабай васильковый василёк вебинар векторизация верста витраж волчонок Воркута воспроизводимость вулканология высокотехнологичный выхухоль георгин гиацинт гладиолус гортензия дезинфекция демография дендрология Державинск детализация дикобраз документирование Евдокия Евсей Есик Жанаозен Жаркент Жезказган Жетысай жимолость Житикара Зайсан зайчонок запрограммировав землеройка Зеренда изумрудный инициализация Иссык ихтиология Калбатау камыш Капитон Капшагай Караганда Каражал Каратау Каркаралинск картография Каскелен каштан квантование квиллинг кедр Кентау кинематография кипарис кипарисовый кластеризация ковыль Кокшетау Колыма Конаев коралловый Костанай краудсорсинг криптовалюта криптография Курчатов Курчум Кызылорда лавандовый лексикография лемматизация Лепсы Лисаковск лисёнок Лукьян Магадан Макинск Мамлютка Марфа масштабируемость Матрёна Мерке метеорология микология многофункциональный можжевельник можжевёловый муравьед Назар недооценённый нейробиология Норильск нормализация океанография оленёнок орнитология Павлодар палеонтология папоротник Пелагея переносимость переосмысливая Петропавловск пихта поддерживаемость подснежник Прасковья Прохор расширяемость расшифровка резеда реставрация Риддер росомаха Рудный рябина Савелий Салехард самоорганизация Сарань Сарканд Сатпаев сегментация сейсмология скрапбукинг слонёнок совместимость стартап Степан Степногорск стереометрия стриминг Сургут Талгар Талдыкорган Тараз Текели Темиртау тестируемость тигрёнок Тимофей типографика Тобольск токенизация топография тригонометрия Туркестан Углич Уральск Ушарал Федосья Феофан фиалка фотограмметрия Харитон хореография хризантема Хромтау цикламен Череповец Шахтинск Шымкент Щучинск эвкалипт Экибастуз Элиста энтомология ягель Якутск янтарный
""".split()

MIXED_DEV = block_lines(r"""
Мы обсудили Docker и Kubernetes на встрече.
I sent the отчёт to my manager yesterday.
Давай встретимся в 18:00 в Zoom.
Он работает в IT компании уже три года.
Please check the PR before Friday.
Я обновил конфигурацию Cargo и запушил изменения.
The meeting перенесли на четверг.
Нужно сделать backup перед deploy.
Send me the ссылку на документацию.
Мы используем Slack для рабочих чатов.
The client liked our новый дизайн.
Я забыл пароль от GitHub аккаунта.
Let's review the API documentation together.
Она написала комментарий в Jira задаче.
Please update the таблицу с ценами.
Мы заказали кофе через delivery сервис.
The report is готов, можно отправлять.
Я проверю email и отвечу позже.
Our team использует Python и Rust.
Не забудь добавить задачу в Trello.
Can you share the файл in the chat?
Я скачал приложение из App Store.
The server упал вчера вечером.
Мы настроили CI/CD для проекта.
Please reply to the клиент до обеда.
Я посмотрел новый release notes.
The presentation будет завтра в 10.
Он запушил fix в main branch.
Давай обсудим roadmap на созвоне.
I need the доступ к репозиторию.
""")
MIXED_SEALED = block_lines(r"""
Мы развернули новый сервер в AWS.
She sent the письмо вчера утром.
Давай созвонимся в Google Meet в три.
Он работает backend разработчиком.
Please approve the invoice in the portal.
Я закоммитил изменения в Git.
The deadline перенесли на понедельник.
Нужно обновить README перед релизом.
Send me the ссылку на Figma макет.
Мы общаемся в Telegram каждый день.
The customer approved наш план.
Я сменил пароль в личном кабинете.
Let's test the new feature on staging.
Она добавила комментарий в задачу.
Please fill in the форму обратной связи.
Мы заказали доставку через интернет.
The document готов к подписанию.
Я проверю почту и перезвоню.
Our studio использует Blender и Photoshop.
Не забудь записать встречу в календарь.
Can you open the файл на компьютере?
Я установил обновление из Play Market.
The laptop сломался перед презентацией.
Мы настроили автоматический deploy.
Please call the офис до шести.
Я прочитал новые правила компании.
The workshop пройдёт в пятницу.
Он отправил pull request на проверку.
Давай обсудим бюджет на следующий квартал.
I need the договор до конца недели.
""")

RUN_MESSAGES_DEV_EN = block_lines(r"""
hey can you send me the report
let us meet at the office tomorrow
i will call you after lunch
please check the file before friday
we need to finish this task today
sorry i missed your message earlier
thanks for your help with the project
do you want to grab some coffee
i am running late this morning
the train leaves in ten minutes
she forgot to bring her notebook
he said the meeting was canceled
we should book the tickets now
my phone is almost out of battery
please do not forget the keys
i will wait for you outside
they are moving to a new apartment
the weather looks great today
can you pick up some bread
we had a wonderful time yesterday
let me know when you arrive
i will send the photos tonight
please remember to lock the door
he is working from home today
she will join us for dinner
""")
RUN_MESSAGES_DEV_RU = block_lines(r"""
привет как у тебя дела
давай встретимся после работы
я отправлю тебе файл вечером
не забудь купить хлеб домой
мы уже почти закончили проект
спасибо большое за твою помощь
ты хочешь выпить кофе
я немного опоздаю сегодня
поезд отправляется через десять минут
она забыла взять свой ноутбук
он сказал что встреча отменилась
нам нужно купить билеты сейчас
у меня почти сел телефон
пожалуйста не забудь ключи
я подожду тебя на улице
они переезжают в новую квартиру
сегодня отличная погода
можешь купить немного хлеба
мы вчера отлично провели время
напиши мне когда приедешь
я отправлю фотографии сегодня вечером
не забудь закрыть дверь на ключ
он сегодня работает из дома
она присоединится к нам на ужин
давай обсудим это завтра утром
""")
RUN_MESSAGES_SEALED_EN = block_lines(r"""
hi i just got your email
can we meet before the deadline
please bring the documents to the office
i will finish the draft tonight
we should order dinner for the team
she already sent the invitation
do you know where the keys are
the client asked for a new estimate
let us review the budget tomorrow
i forgot to charge my laptop
he will pick you up at the station
they finished the report last night
we need to update the schedule
please call me when you land
my brother is visiting next week
she wants to learn piano
the package should arrive on monday
can you help me move the table
i will book a table for two
we watched a great movie yesterday
he lost his wallet on the bus
the store is open until nine
please turn off the lights
i hope the weather stays nice
they are planning a summer trip
""")
RUN_MESSAGES_SEALED_RU = block_lines(r"""
привет я только что получил письмо
давай встретимся до дедлайна
принеси пожалуйста документы в офис
я закончу черновик сегодня вечером
нам нужно заказать ужин для команды
она уже отправила приглашение
ты знаешь где лежат ключи
клиент попросил новую смету
давай обсудим бюджет завтра
я забыл зарядить ноутбук
он встретит тебя на вокзале
они закончили отчёт вчера ночью
нам нужно обновить расписание
позвони мне когда приземлишься
мой брат приезжает на следующей неделе
она хочет научиться играть на пианино
посылка должна прийти в понедельник
можешь помочь мне передвинуть стол
я забронирую столик на двоих
мы вчера посмотрели отличный фильм
он потерял кошелёк в автобусе
магазин открыт до девяти
пожалуйста выключи свет
надеюсь погода останется хорошей
они планируют летнюю поездку
""")

BOUNDARY_DEV_EN = block_lines(r"""
Hello! How are you today?
Wait... did you hear that?
She asked, "Where is the key?"
He replied: "It's on the table."
First line of chat. | Second line starts here.
Meeting notes: | - Call the client | - Send the report
Really?! I did not know that.
Well, let us try again later.
In the message she wrote: "See you tomorrow!"
On Monday we updated the website. On Tuesday we tested it.
(Please read the instructions carefully.)
Draft one. | Draft two begins with this sentence.
Wow, that was unexpected!
Okay, I will check it now.
He said "yes" and left the room.
Line one: check the server. | Line two: restart the app.
Stop! Do not touch that button.
Sorry, I forgot your name.
After lunch, we walked to the park.
The list is ready. | Next item: buy milk.
""")
BOUNDARY_DEV_RU = block_lines(r"""
Привет! Как у тебя дела сегодня?
Подожди... ты это слышал?
Она спросила: «Где лежат ключи?»
Он ответил: «Они на столе».
Первая строка чата. | Вторая строка начинается здесь.
Заметки со встречи: | - Позвонить клиенту | - Отправить отчёт
Серьёзно?! Я этого не знал.
Хорошо, давай попробуем ещё раз позже.
В сообщении она написала: «Увидимся завтра!»
В понедельник мы обновили сайт. Во вторник мы его проверили.
(Пожалуйста, внимательно прочитай инструкцию.)
Черновик один. | Черновик два начинается с этого предложения.
Ого, вот это неожиданно!
Ладно, я сейчас всё проверю.
Он сказал «да» и вышел из комнаты.
Строка один: проверь сервер. | Строка два: перезапусти приложение.
Стой! Не трогай эту кнопку.
Извини, я забыл твоё имя.
После обеда мы пошли гулять в парк.
Список готов. | Следующий пункт: купить молоко.
""")
BOUNDARY_SEALED_EN = block_lines(r"""
Good morning! Did you sleep well?
Hold on... I think I forgot something.
She asked, "Is the door locked?"
He answered: "Yes, it is."
First paragraph. | Second paragraph begins here.
Plan for today: | - Review the code | - Call the team
What?! That cannot be right.
Well, let us check the schedule again.
In her email she wrote: "Meet me at noon."
On Friday we shipped the update. On Saturday we rested.
(Please keep the receipt for later.)
Version one. | Version two starts with this line.
Amazing, that worked on the first try!
Okay, I will send the invitation today.
He replied "no" and closed the door.
Step one: open the app. | Step two: enter the code.
Careful! The paint is still wet.
Sorry, I left my umbrella at home.
Before dinner, we set the table together.
The draft is ready. | Next task: print two copies.
""")
BOUNDARY_SEALED_RU = block_lines(r"""
Доброе утро! Ты хорошо спал?
Подожди... кажется, я кое-что забыл.
Она спросила: «Дверь заперта?»
Он ответил: «Да, заперта».
Первый абзац. | Второй абзац начинается здесь.
План на сегодня: | - Проверить код | - Позвонить команде
Что?! Этого не может быть.
Ладно, давай ещё раз проверим расписание.
В письме она написала: «Встретимся в полдень».
В пятницу мы выпустили обновление. В субботу мы отдыхали.
(Пожалуйста, сохрани чек на всякий случай.)
Первая версия. | Вторая версия начинается с этой строки.
Здорово, получилось с первой попытки!
Хорошо, я отправлю приглашение сегодня.
Он ответил «нет» и закрыл дверь.
Шаг один: открой приложение. | Шаг два: введи код.
Осторожно! Краска ещё мокрая.
Извини, я оставил зонт дома.
Перед ужином мы вместе накрыли на стол.
Черновик готов. | Следующая задача: распечатать два экземпляра.
""")


# ============================================================================
# Generators
# ============================================================================

def choose_run_windows(tokens, min_len=2, max_len=4, max_windows=3):
    """Choose contiguous windows of 2..max_len flippable tokens."""
    segments = []
    cur = []
    for i, t in enumerate(tokens):
        if flip_word(t["word"], word_lang(t["word"])) is not None:
            cur.append(i)
        else:
            if len(cur) >= min_len:
                segments.append(cur)
            cur = []
    if len(cur) >= min_len:
        segments.append(cur)
    windows = []
    for seg in segments:
        L = len(seg)
        if L < min_len:
            continue
        first_len = min(max_len, L)
        cand = [(seg[0], first_len)]
        if L >= 3 and max_len >= 3:
            l2 = min(max_len - 1, L - 1)
            if l2 >= min_len:
                cand.append((seg[1], l2))
        if L >= min_len:
            cand.append((seg[L - min_len], min_len))
        if L >= 4 and max_len >= 4:
            l3 = min(max_len, L)
            off = max(0, (L - l3) // 2)
            cand.append((seg[off], l3))
        for w in cand:
            if w not in windows:
                windows.append(w)
            if len(windows) >= max_windows:
                return windows
    return windows[:max_windows]


def add_common_phrases(b, split, rng):
    blocks = []
    if split == "dev":
        blocks = [(COMMON_DEV_EN, "en"), (COMMON_DEV_RU, "ru")]
    else:
        blocks = [(COMMON_SEALED_EN, "en"), (COMMON_SEALED_RU, "ru")]
    for sentences, _lang in blocks:
        for text in sentences:
            tokens = tokenize(text)
            if len(tokens) < 3:
                continue
            # valid variant: all words typed in the correct layout
            typed_text, new_pos = make_modified(text, tokens, set())
            b.add_variant_rows(
                text, tokens, typed_text, new_pos, set(), "common_phrases",
                lambda i, flipped: ["phrase"],
            )
            # single-wrong variants
            eligible = [
                i for i, t in enumerate(tokens)
                if flip_word(t["word"], word_lang(t["word"])) is not None
            ]
            long_eligible = [i for i in eligible if len(tokens[i]["word"]) >= 4]
            pool = long_eligible or eligible
            targets = []
            if pool:
                for idx in (pool[len(pool) // 2], pool[0], pool[-1]):
                    if idx not in targets:
                        targets.append(idx)
                    if len(targets) == 2:
                        break
            for idx in targets:
                typed_text, new_pos = make_modified(text, tokens, {idx})
                b.add_variant_rows(
                    text, tokens, typed_text, new_pos, {idx}, "common_phrases",
                    lambda i, flipped: ["phrase", "single"] if flipped else ["phrase"],
                )
            # consecutive wrong runs (2-3 words)
            for st, ln in choose_run_windows(tokens, min_len=2, max_len=3, max_windows=2):
                flip_set = set(range(st, st + ln))
                typed_text, new_pos = make_modified(text, tokens, flip_set)
                b.add_variant_rows(
                    text, tokens, typed_text, new_pos, flip_set, "common_phrases",
                    lambda i, flipped, ln=ln: ["phrase", "run", f"run{ln}"] if flipped else ["phrase"],
                )


def add_short_isolated(b, split):
    ru_words = [
        w for w in sorted(set(SHORT_WORDS_RU))
        if re.fullmatch(r"[а-яё]+", w) and 1 <= len(w) <= 5
    ]
    en_words = [
        w for w in sorted(set(SHORT_WORDS_EN))
        if re.fullmatch(r"[a-z]+", w) and 1 <= len(w) <= 5
    ]
    ru_dev, ru_sealed = split_disjoint(ru_words)
    en_dev, en_sealed = split_disjoint(en_words)
    ru_pool = ru_dev if split == "dev" else ru_sealed
    en_pool = en_dev if split == "dev" else en_sealed
    for word in ru_pool:
        b.emit("short_isolated", len(word), ["valid", "isolated"], "ToEn",
               word, word, "", "")
        flipped = flip_word(word, "ru")
        if flipped is None:
            continue
        flags = ["wrong", "isolated"]
        if has_punctkeys(flipped):
            flags.append("punctkeys")
        b.emit("short_isolated", len(word), flags, "ToRu",
               flipped, word, "", "")
    for word in en_pool:
        b.emit("short_isolated", len(word), ["valid", "isolated"], "ToRu",
               word, word, "", "")
        flipped = flip_word(word, "en")
        if flipped is None:
            continue
        b.emit("short_isolated", len(word), ["wrong", "isolated"], "ToEn",
               flipped, word, "", "")


def add_short_context(b, split):
    if split == "dev":
        blocks = [
            (block_lines(r'''
I am at the bus stop now.
Yes, we can go to the park.
No, he did not see you there.
Hi, how are you doing today?
It is okay, I will fix it.
The cat is on the old red sofa.
She had a big cup of tea.
Do you want to sit by the window?
My mom said we are late.
Let me know if it works.
We got two new books for you.
He put the key in his bag.
I saw her at the shop yesterday.
They are not here yet.
Can you get me a glass of water?
This is the best day of my life.
It was fun to run in the sun.
Please do not forget your hat.
I think we need more time.
Her dog ran out of the yard.
Are you sure that is the right way?
Just sit down and take a rest.
Wow, that was a great game!
Hey, look at that big blue car.
Okay, let us meet at six.
Lol, my cat did it again.
Bro, did you see the new map?
I hope you have a good night.
We had to wait for the bus.
She can sing and play the guitar.
'''), "en"),
            (block_lines(r'''
Я сейчас на остановке.
Да, мы можем пойти в парк.
Нет, он тебя там не видел.
Привет, как ты сегодня?
Всё хорошо, я всё исправлю.
Кот лежит на старом красном диване.
У неё была большая чашка чая.
Ты хочешь сесть у окна?
Мама сказала, что мы опоздали.
Дай знать, если это работает.
Мы взяли две новые книги для тебя.
Он положил ключ в свою сумку.
Я видел её в магазине вчера.
Их ещё нет здесь.
Можешь дать мне стакан воды?
Это лучший день в моей жизни.
Было весело бегать на солнце.
Не забудь свою шапку.
Я думаю, нам нужно больше времени.
Её собака убежала со двора.
Ты уверен, что это правильный путь?
Просто сядь и отдохни.
Ого, это была отличная игра!
Эй, смотри на эту большую синюю машину.
Хорошо, давай встретимся в шесть.
Она умеет петь и играть на гитаре.
Мы должны были ждать автобус.
Я надеюсь, у тебя была хорошая ночь.
Он дал мне свой старый словарь.
Что ты будешь делать завтра утром?
'''), "ru"),
        ]
    else:
        blocks = [
            (block_lines(r'''
We are all in the same room.
No, it was not my fault.
Hi, can I ask you a quick question?
Yes, the key is on the desk.
I will be back in ten minutes.
The boy put his toys in the box.
She is not at home right now.
Do you have any good news for me?
My dad let me use his car.
It is too hot to run outside.
He can get you a cup of coffee.
They were at the zoo with the kids.
We saw a big fish in the lake.
Are you free on the sixth of May?
That was the best tea I ever had.
Please put the red pen on my book.
I got a new job last week.
You can sit here and wait for her.
How did you find that old map?
Let us go for a walk in the park.
Ok, I will call you at six.
Hey, do not forget the cake!
Lol, that dog is so funny.
Bro, where did you put my bag?
Wow, it is cold in this room.
The sun was hot all day long.
She had to pay for the bus.
I am sure we can do it.
My son has a red cap and a blue hat.
Can you see the cat on the bed?
'''), "en"),
            (block_lines(r'''
Мы все в одной комнате.
Нет, это была не моя вина.
Привет, можно задать тебе быстрый вопрос?
Да, ключ лежит на столе.
Я вернусь через десять минут.
Мальчик положил игрушки в коробку.
Её нет дома прямо сейчас.
У тебя есть для меня хорошие новости?
Папа разрешил мне взять его машину.
Слишком жарко, чтобы бегать на улице.
Он может принести тебе чашку кофе.
Они были в зоопарке с детьми.
Мы видели большую рыбу в озере.
Ты свободен шестого мая?
Это был лучший чай, который я пил.
Положи, пожалуйста, красную ручку на мою книгу.
Я получил новую работу на прошлой неделе.
Ты можешь сидеть здесь и ждать её.
Как ты нашёл эту старую карту?
Давай пойдём гулять в парк.
Хорошо, я позвоню тебе в шесть.
Эй, не забудь торт!
Ого, эта собака такая смешная.
Брат, куда ты положил мою сумку?
Ух ты, в этой комнате холодно.
Солнце было жарким весь день.
Ей пришлось заплатить за автобус.
Я уверен, мы справимся.
У моего сына красная кепка и синяя шапка.
Ты видишь кота на кровати?
'''), "ru"),
        ]
    for sentences, _lang in blocks:
        for text in sentences:
            tokens = tokenize(text)
            for t in tokens:
                word = t["word"]
                if not word.isalpha() or not (1 <= len(word) <= 5):
                    continue
                before = text[:t["start"]]
                if not before.strip():
                    continue
                after = text[t["end"]:]
                lang = word_lang(word)
                common = case_flags(word)
                if t["trailing"]:
                    common.append("trailing_punct")
                if is_quoted_adjacent(text, t["start"], t["end"]):
                    common.append("quoted")
                token = word + t["trailing"]
                b.emit("short_context", len(word),
                       ["valid", "context_short", "short"] + common,
                       dir_valid(lang), token, token, before, after)
                flipped = flip_word(word, lang)
                if flipped is None:
                    continue
                wflags = ["wrong", "context_short", "short"] + common
                if has_punctkeys(flipped):
                    wflags.append("punctkeys")
                b.emit("short_context", len(word), wflags, dir_wrong(lang),
                       flipped + t["trailing"], token, before, after)


TECH_CONTEXTS = {
    "dev": [
        ("We use ", " in our project.", "context_en"),
        ("Please open ", " and check it.", "context_en"),
        ("Run ", " from the terminal.", "context_en"),
        ("$ ", " --help", "context_shell"),
        ("const ", " = null;", "context_code"),
        ("Мы используем ", " в проекте.", "context_ru"),
        ("Открой ", " и проверь.", "context_ru"),
        ("Запусти ", " в терминале.", "context_ru"),
    ],
    "sealed": [
        ("The docs mention ", " on page two.", "context_en"),
        ("Our team relies on ", " every day.", "context_en"),
        ("Someone typed ", " in the chat.", "context_en"),
        ("> ", " && echo done", "context_shell"),
        ("let ", " = await fetch(url);", "context_code"),
        ("В документации упоминается ", ".", "context_ru"),
        ("Наша команда использует ", " каждый день.", "context_ru"),
        ("Кто-то написал ", " в чате.", "context_ru"),
    ],
}


# Layout-flip-like identifier fixtures are only fair in explicit code/shell
# contexts, not in ordinary prose carriers where a lone flip-like token should
# be corrected.
TECH_CODE_SHELL_ONLY = {"ghbdtn", "Ghbdtn_var"}
TECH_FLIP_LIKE = {"ghbdtn", "Ghbdtn_var"}


def add_technical(b, split):
    contexts = TECH_CONTEXTS[split]
    for sub, items in TECH.items():
        dev_items, sealed_items = split_disjoint(items)
        pool = dev_items if split == "dev" else sealed_items
        is_ru = sub == "russian_tech"
        category = "valid_technical_ru" if is_ru else "valid_technical_en"
        dir_ = "ToEn" if is_ru else "ToRu"
        for token in pool:
            if not token or any(c.isspace() or c in "\t\n\r" for c in token):
                continue
            for before, after, ctxflag in contexts:
                if is_ru and ctxflag in ("context_code", "context_shell"):
                    continue
                if token in TECH_CODE_SHELL_ONLY and ctxflag not in ("context_code", "context_shell"):
                    continue
                flags = ["valid", "technical", sub, ctxflag]
                if token in TECH_FLIP_LIKE:
                    flags.append("flip_like_identifier")
                flags += case_flags(token)
                b.emit(category, len(token), flags, dir_, token, token, before, after)


CAP_CARRIERS = {
    ("dev", "ru"): [
        ("Он сказал: «", "» и улыбнулся.", ["quoted"]),
        ("Мы часто говорим: ", ".", ["sentence_context"]),
        ("Сообщение: ", " — проверь, пожалуйста.", ["sentence_context"]),
        ("(", ") — пояснение.", ["bracketed"]),
        ("", " — это важно.", ["sentence_start"]),
    ],
    ("sealed", "ru"): [
        ("Она написала: «", "» в чате.", ["quoted"]),
        ("На доске было слово ", " и стрелка.", ["sentence_context"]),
        ("Ты слышал, как звучит ", " в песне?", ["sentence_context"]),
        ("[Черновик] ", " — исправить позже.", ["bracketed"]),
        ("«", "»", ["quoted"]),
    ],
    ("dev", "en"): [
        ("He said, \"", "\" and smiled.", ["quoted"]),
        ("Please write the word ", " on the board.", ["sentence_context"]),
        ("The label reads: ", " — check it.", ["sentence_context"]),
        ("(", ") in the notes.", ["bracketed"]),
        ("", " appears in the draft.", ["sentence_start"]),
    ],
    ("sealed", "en"): [
        ("She asked, \"", "\" in the email.", ["quoted"]),
        ("We saw ", " at the top of the page.", ["sentence_context"]),
        ("«", "» was written on the card.", ["quoted"]),
        ("Draft: ", " [needs review]", ["bracketed"]),
        ("", " is the first word.", ["sentence_start"]),
    ],
}


def add_capitalization(b, split):
    ru_core = list(CAP_RU_CORE)
    ru_extra = [
        w for w in sorted(set(CAP_RU_POOL))
        if re.fullmatch(r"[а-яё]+", w) and w not in ru_core
    ]
    en_words = [
        w for w in sorted(set(CAP_EN_POOL))
        if re.fullmatch(r"[a-z]+", w)
    ]
    ru_dev, ru_sealed = split_disjoint(ru_extra)
    en_dev, en_sealed = split_disjoint(en_words)
    ru_pool = ru_core + (ru_dev if split == "dev" else ru_sealed)
    en_pool = en_dev if split == "dev" else en_sealed
    for lang, words in (("ru", ru_pool), ("en", en_pool)):
        carriers = CAP_CARRIERS[(split, lang)]
        for wi, word in enumerate(words):
            modes = [
                ("lower", word.lower(), "lower"),
                ("title", word[:1].upper() + word[1:].lower(), "cap"),
                ("upper", word.upper(), "caps"),
            ]
            suffixes = ["", ".", "!", "?", ","]
            for mi, (mode_name, cased, case_tag) in enumerate(modes):
                for si, suffix in enumerate(suffixes):
                    variant_idx = mi * len(suffixes) + si
                    before, after, ctxflags = carriers[(wi * 7 + variant_idx) % len(carriers)]
                    base = ["cap_punct", case_tag] + list(ctxflags)
                    if suffix:
                        base.append("trailing_punct")
                    vtoken = cased + suffix
                    b.emit("capitalization_punctuation", len(word),
                           ["valid"] + base, dir_valid(lang),
                           vtoken, vtoken, before, after)
                    flipped = flip_word(cased, lang)
                    if flipped is None:
                        continue
                    wflags = ["wrong"] + base
                    if has_punctkeys(flipped):
                        wflags.append("punctkeys")
                    b.emit("capitalization_punctuation", len(word),
                           wflags, dir_wrong(lang),
                           flipped + suffix, vtoken, before, after)


def kazakh_letter_flag(word):
    if any(ch in KAZAKH_SPECIAL for ch in word):
        return "kazakh_letters"
    return "shared_cyrillic"


def add_kazakh(b, split):
    def kz_ok(w):
        return bool(re.fullmatch(rf"[{CYR_ALPHA}]+", w))

    core = list(KAZAKH_CORE)
    extras = [
        w for w in sorted(set(KAZAKH_WORDS))
        if kz_ok(w) and w not in core
    ]
    dev_extra, sealed_extra = split_disjoint(extras)
    words = core + (dev_extra if split == "dev" else sealed_extra)
    if split == "dev":
        carriers = [
            ("Бұл сөз ", " деп аталады.", "context_kazakh"),
            ("В Казахстане говорят ", ".", "context_ru"),
            ("Сабақта мына сөз кездесті: ", ".", "context_kazakh"),
        ]
        sentences = KAZAKH_SENTENCES_DEV
    else:
        carriers = [
            ("Мысалы, ", " сөзі жиі қолданылады.", "context_kazakh"),
            ("Он произнёс слово ", " по-казахски.", "context_ru"),
            ("Сөздікте ", " деген сөз бар.", "context_kazakh"),
        ]
        sentences = KAZAKH_SENTENCES_SEALED
    for word in words:
        base = ["valid", "kazakh", kazakh_letter_flag(word)] + case_flags(word)
        for before, after, ctxflag in carriers:
            b.emit("valid_kazakh", len(word), base + [ctxflag], "ToEn",
                   word, word, before, after)
    for text in sentences:
        tokens = tokenize(text)
        for t in tokens:
            word = t["word"]
            # Whole Unicode Cyrillic/Kazakh words only; never single-letter
            # fragments from words containing Kazakh-specific letters.
            if not kz_ok(word) or len(word) < 2:
                continue
            flags = ["valid", "kazakh", "sentence", kazakh_letter_flag(word)] + case_flags(word)
            if t["trailing"]:
                flags.append("trailing_punct")
            if is_quoted_adjacent(text, t["start"], t["end"]):
                flags.append("quoted")
            token = word + t["trailing"]
            b.emit("valid_kazakh", len(word), flags, "ToEn", token, token,
                   text[:t["start"]], text[t["end"]:])


def add_transliteration(b, split, lex_en, lex_ru):
    tokens = []
    for w in sorted(set(TRANSLIT_TOKENS)):
        if not (w.isascii() and w.isalpha() and w.islower() and 2 <= len(w) <= 24):
            continue
        if in_lexicon(lex_en, w):
            continue
        flipped = flip_word(w, "en")
        if flipped and in_lexicon(lex_ru, flipped):
            continue
        tokens.append(w)
    if split == "dev":
        print(f"transliteration tokens after lex filter: {len(tokens)}", file=sys.stderr)
    dev_tokens, sealed_tokens = split_disjoint(tokens)
    pool = dev_tokens if split == "dev" else sealed_tokens
    if split == "dev":
        carriers = [
            ("ya napisal ", " v chate", "context_translit"),
            ("privet, ", ", kak dela?", "context_translit"),
            ("spasibo za ", ", horoshego dnya", "context_translit"),
        ]
    else:
        carriers = [
            ("ona skazala ", " segodnya utrom", "context_translit"),
            ("horosho, ", ", zavtra pogovorim", "context_translit"),
            ("poka, ", ", do vstrechi", "context_translit"),
        ]
    for token in pool:
        b.emit("valid_transliteration", len(token),
               ["valid", "transliteration", "isolated"], "ToRu",
               token, token, "", "")
        for before, after, ctxflag in carriers:
            b.emit("valid_transliteration", len(token),
                   ["valid", "transliteration", ctxflag], "ToRu",
                   token, token, before, after)


def add_unknown(b, split, lex_en, lex_ru):
    def dedupe_ci(items):
        seen = set()
        out = []
        for x in items:
            k = x.lower()
            if k in seen:
                continue
            seen.add(k)
            out.append(x)
        return out

    en_pool_all = [
        w for w in dedupe_ci(UNKNOWN_EN)
        if w.isascii() and w.isalpha() and 2 <= len(w) <= 24
        and not in_lexicon(lex_en, w)
    ]
    ru_pool_all = [
        w for w in dedupe_ci(UNKNOWN_RU)
        if re.fullmatch(r"[А-Яа-яЁё]+", w) and 2 <= len(w) <= 24
        and not in_lexicon(lex_ru, w)
    ]
    en_pool_all.sort(key=lambda w: w.lower())
    ru_pool_all.sort(key=lambda w: w.lower())
    if split == "dev":
        print(f"unknown pools after lex filter: en={len(en_pool_all)} ru={len(ru_pool_all)}",
              file=sys.stderr)
    en_dev, en_sealed = split_disjoint(en_pool_all)
    ru_dev, ru_sealed = split_disjoint(ru_pool_all)
    en_pool = en_dev if split == "dev" else en_sealed
    ru_pool = ru_dev if split == "dev" else ru_sealed
    en_valid_ctx = [
        ("", "", "isolated"),
        ("We talked about ", " during the meeting.", "context_en"),
        ("The term ", " appears in the notes.", "context_en"),
    ]
    ru_valid_ctx = [
        ("", "", "isolated"),
        ("Мы обсудили ", " на встрече.", "context_ru"),
        ("В словаре есть слово ", " и пример.", "context_ru"),
    ]
    en_wrong_ctx = [
        ("We discussed ", " in the meeting.", "context_en_strong"),
        ("She mentioned ", " during lunch.", "context_en_strong"),
    ]
    ru_wrong_ctx = [
        ("Мы обсудили ", " на встрече.", "context_ru_strong"),
        ("Она упомянула ", " в разговоре.", "context_ru_strong"),
    ]
    for word in en_pool:
        base = ["unknown", "unknown_en"] + case_flags(word)
        if word[0].isupper():
            base.append("name")
        else:
            base.append("rare_word")
        for before, after, ctxflag in en_valid_ctx:
            b.emit("valid_unknown_en", len(word),
                   ["valid"] + base + [ctxflag], "ToRu",
                   word, word, before, after)
        flipped = flip_word(word, "en")
        if flipped is None:
            continue
        for before, after, ctxflag in en_wrong_ctx:
            b.emit("wrong_unknown_ru_to_en", len(word),
                   ["wrong", "unknown", "unknown_recovery", "ru_to_en",
                    ctxflag] + case_flags(word),
                   "ToEn", flipped, word, before, after)
    for word in ru_pool:
        base = ["unknown", "unknown_ru"] + case_flags(word)
        if word[0].isupper():
            base.append("name")
        else:
            base.append("rare_word")
        for before, after, ctxflag in ru_valid_ctx:
            b.emit("valid_unknown_ru", len(word),
                   ["valid"] + base + [ctxflag], "ToEn",
                   word, word, before, after)
        flipped = flip_word(word, "ru")
        if flipped is None:
            continue
        for before, after, ctxflag in ru_wrong_ctx:
            flags = ["wrong", "unknown", "unknown_recovery", "en_to_ru",
                     ctxflag] + case_flags(word)
            if has_punctkeys(flipped):
                flags.append("punctkeys")
            b.emit("wrong_unknown_en_to_ru", len(word), flags, "ToRu",
                   flipped, word, before, after)


def add_mixed(b, split, rng):
    sentences = MIXED_DEV if split == "dev" else MIXED_SEALED
    for text in sentences:
        tokens = tokenize(text)
        if len(tokens) < 3:
            continue
        typed_text, new_pos = make_modified(text, tokens, set())

        def valid_tag(i, flipped, tokens=tokens):
            return ["mixed_language",
                    "latin_token" if word_lang(tokens[i]["word"]) == "en" else "cyrillic_token"]

        b.add_variant_rows(text, tokens, typed_text, new_pos, set(),
                           "mixed_language", valid_tag)
        cyr = [i for i, t in enumerate(tokens)
               if word_lang(t["word"]) == "ru" and len(t["word"]) >= 4
               and flip_word(t["word"], "ru") is not None]
        lat = [i for i, t in enumerate(tokens)
               if word_lang(t["word"]) == "en" and len(t["word"]) >= 4
               and flip_word(t["word"], "en") is not None]
        choices = []
        for cand in (cyr, lat):
            ordered = sorted(cand, key=lambda i: (-len(tokens[i]["word"]), i))
            choices.extend(ordered[:2])
        for idx in choices:
            lang = word_lang(tokens[idx]["word"])
            typed_text, new_pos = make_modified(text, tokens, {idx})

            def tag(i, flipped, lang=lang, tokens=tokens):
                flags = ["mixed_language",
                         "latin_token" if word_lang(tokens[i]["word"]) == "en" else "cyrillic_token"]
                if flipped:
                    flags.append("strong_context")
                    flags.append("wrong_en_to_ru" if lang == "ru" else "wrong_ru_to_en")
                return flags

            b.add_variant_rows(text, tokens, typed_text, new_pos, {idx},
                               "mixed_language", tag)


RUN_TEMPLATES = {
    "dev": {
        "en": {
            "verbs": ["send", "check", "finish", "book", "call", "review", "bring", "fix"],
            "nouns": ["report", "file", "email", "tickets", "meeting", "project", "message", "notes"],
            "whens": ["today", "tomorrow", "before lunch", "this evening", "on friday", "next week"],
            "patterns": [
                "please {verb} the {noun} {when}",
                "i will {verb} the {noun} {when}",
                "can you {verb} the {noun} {when}",
                "we should {verb} the {noun} {when}",
            ],
        },
        "ru": {
            "verbs": ["отправить", "проверить", "закончить", "купить", "позвонить", "посмотреть", "принести", "исправить"],
            "nouns": ["отчёт", "файл", "письмо", "билеты", "встречу", "проект", "сообщение", "заметки"],
            "whens": ["сегодня", "завтра", "до обеда", "вечером", "в пятницу", "на следующей неделе"],
            "patterns": [
                "пожалуйста {verb} {noun} {when}",
                "я {verb} {noun} {when}",
                "можешь {verb} {noun} {when}",
                "нам нужно {verb} {noun} {when}",
            ],
        },
    },
    "sealed": {
        "en": {
            "verbs": ["update", "prepare", "share", "review", "order", "print", "translate", "schedule"],
            "nouns": ["invoice", "schedule", "slides", "contract", "budget", "summary", "agenda", "receipt"],
            "whens": ["on monday", "tonight", "after work", "before noon", "this weekend", "next month"],
            "patterns": [
                "please {verb} the {noun} {when}",
                "i will {verb} the {noun} {when}",
                "can you {verb} the {noun} {when}",
                "we should {verb} the {noun} {when}",
            ],
        },
        "ru": {
            "verbs": ["обновить", "подготовить", "отправить", "проверить", "заказать", "распечатать", "перевести", "запланировать"],
            "nouns": ["счёт", "расписание", "слайды", "договор", "бюджет", "отчёт", "повестку", "квитанцию"],
            "whens": ["в понедельник", "сегодня вечером", "после работы", "до полудня", "на выходных", "в следующем месяце"],
            "patterns": [
                "пожалуйста {verb} {noun} {when}",
                "я {verb} {noun} {when}",
                "можешь {verb} {noun} {when}",
                "нам нужно {verb} {noun} {when}",
            ],
        },
    },
}


def run_messages(split):
    if split == "dev":
        msgs = list(RUN_MESSAGES_DEV_EN) + list(RUN_MESSAGES_DEV_RU)
    else:
        msgs = list(RUN_MESSAGES_SEALED_EN) + list(RUN_MESSAGES_SEALED_RU)
    for lang in ("en", "ru"):
        spec = RUN_TEMPLATES[split][lang]
        for k in range(8):
            pat = spec["patterns"][k % len(spec["patterns"])]
            msg = pat.format(
                verb=spec["verbs"][k % len(spec["verbs"])],
                noun=spec["nouns"][(k * 3 + 1) % len(spec["nouns"])],
                when=spec["whens"][(k * 5 + 2) % len(spec["whens"])],
            )
            msgs.append(msg)
    return msgs


def run_prefix(text, tokens, run_indices, upto, wrong):
    target_idx = run_indices[upto]
    if not wrong:
        return text[:tokens[target_idx]["start"]]
    parts = [text[:tokens[run_indices[0]]["start"]]]
    for k in range(upto):
        t = tokens[run_indices[k]]
        f = flip_word(t["word"], word_lang(t["word"]))
        parts.append(f + t["trailing"])
        next_start = tokens[run_indices[k + 1]]["start"]
        parts.append(text[t["end"]:next_start])
    return "".join(parts)


def add_consecutive_runs(b, split, rng):
    for text in run_messages(split):
        tokens = tokenize(text)
        if len(tokens) < 3:
            continue
        windows = choose_run_windows(tokens, min_len=2, max_len=4, max_windows=3)
        for st, ln in windows:
            run_indices = list(range(st, st + ln))
            if any(flip_word(tokens[i]["word"], word_lang(tokens[i]["word"])) is None
                   for i in run_indices):
                continue
            for upto, idx in enumerate(run_indices):
                t = tokens[idx]
                lang = word_lang(t["word"])
                flipped = flip_word(t["word"], lang)
                if flipped is None:
                    continue
                token = flipped + t["trailing"]
                expected = t["word"] + t["trailing"]
                after = text[t["end"]:]
                pos_flag = "run_start" if upto == 0 else ("run_end" if upto == ln - 1 else "run_middle")
                base = ["wrong", "run", f"run{ln}", f"pos{upto}", pos_flag]
                base += case_flags(t["word"])
                if t["trailing"]:
                    base.append("trailing_punct")
                if has_punctkeys(flipped):
                    base.append("punctkeys")
                before_wrong = run_prefix(text, tokens, run_indices, upto, True)
                b.emit("consecutive_runs", len(t["word"]),
                       base + ["prefix_wrong"], dir_wrong(lang),
                       token, expected, before_wrong, after)
                if upto > 0:
                    before_corr = run_prefix(text, tokens, run_indices, upto, False)
                    b.emit("consecutive_runs", len(t["word"]),
                           base + ["prefix_corrected"], dir_wrong(lang),
                           token, expected, before_corr, after)


BOUNDARY_TEMPLATE_SLOTS = {
    ("dev", "en"): (
        ["Hello", "Hi", "Sorry", "Okay"],
        ["can you check the report", "we should call the client tomorrow",
         "the train leaves at six", "please send me the file",
         "i will wait outside", "she forgot her keys at home"],
    ),
    ("dev", "ru"): (
        ["Привет", "Извини", "Хорошо", "Слушай"],
        ["можешь проверить отчёт", "нам нужно позвонить клиенту завтра",
         "поезд отправляется в шесть", "пришли мне файл пожалуйста",
         "я подожду на улице", "она забыла ключи дома"],
    ),
    ("sealed", "en"): (
        ["Morning", "Hey", "Thanks", "Well"],
        ["can you review the invoice", "we should prepare the slides tonight",
         "the bus arrives at seven", "please share the agenda with me",
         "i will call after work", "he left his notebook at home"],
    ),
    ("sealed", "ru"): (
        ["Доброе утро", "Эй", "Спасибо", "Ладно"],
        ["можешь проверить счёт", "нам нужно подготовить слайды вечером",
         "автобус приходит в семь", "поделись повесткой пожалуйста",
         "я позвоню после работы", "он оставил блокнот дома"],
    ),
}


def boundary_template_sentences(split, lang):
    greetings, clauses = BOUNDARY_TEMPLATE_SLOTS[(split, lang)]
    out = []
    for i in range(16):
        mode = i % 4
        g = greetings[(i // 4) % len(greetings)]
        c = clauses[(i // 4) % len(clauses)]
        if mode == 0:
            out.append(f"{g}! {c}.")
        elif mode == 1:
            if lang == "en":
                out.append(f"Note: {c}. | Next: check it.")
            else:
                out.append(f"Заметка: {c}. | Далее: проверь.")
        elif mode == 2:
            if lang == "en":
                out.append(f'She said: "{c}."')
            else:
                out.append(f"Она сказала: «{c}».")
        else:
            out.append(f"({c}.)")
    return out


def classify_boundary(text, start):
    before = text[:start]
    flags = []
    if before == "":
        flags.append("sentence_start")
    else:
        stripped = before.rstrip(" ")
        if before.endswith(" | ") or (before.endswith(" ") and stripped.endswith("|")):
            flags.append("line_start")
        else:
            last = stripped[-1] if stripped else ""
            if last in "«\"'([":
                if last in "«\"'":
                    flags.append("inside_quote")
                else:
                    flags.append("after_open_bracket")
            elif last in "»\"')]":
                if last in "»\"')":
                    flags.append("after_quote")
                else:
                    flags.append("after_bracket")
            elif last == ".":
                flags.append("after_period")
            elif last == "!":
                flags.append("after_exclaim")
            elif last == "?":
                flags.append("after_question")
            elif last == ",":
                flags.append("after_comma")
            elif last == ";":
                flags.append("after_semicolon")
            elif last == ":":
                flags.append("after_colon")
            elif last in "—–-":
                flags.append("after_dash")
    if not flags:
        return []
    if " | " in text and "multiline" not in flags:
        flags.append("multiline")
    out = ["boundary"]
    for f in flags:
        if f not in out:
            out.append(f)
    return out


def add_rapid_typing(b, split, rng):
    blocks = []
    if split == "dev":
        blocks = [
            (BOUNDARY_DEV_EN, "en"),
            (BOUNDARY_DEV_RU, "ru"),
        ]
    else:
        blocks = [
            (BOUNDARY_SEALED_EN, "en"),
            (BOUNDARY_SEALED_RU, "ru"),
        ]
    sentences = []
    for block, lang in blocks:
        sentences.extend(block)
        sentences.extend(boundary_template_sentences(split, lang))
    for text in sentences:
        tokens = tokenize(text)
        for t in tokens:
            bflags = classify_boundary(text, t["start"])
            if not bflags:
                continue
            word = t["word"]
            lang = word_lang(word)
            flipped = flip_word(word, lang)
            if flipped is None:
                continue
            before = text[:t["start"]]
            after = text[t["end"]:]
            common = ["rapid_typing"] + bflags + case_flags(word)
            if t["trailing"]:
                common.append("trailing_punct")
            token = word + t["trailing"]
            b.emit("rapid_typing", len(word), ["valid"] + common,
                   dir_valid(lang), token, token, before, after)
            wflags = ["wrong"] + common
            if has_punctkeys(flipped):
                wflags.append("punctkeys")
            b.emit("rapid_typing", len(word), wflags, dir_wrong(lang),
                   flipped + t["trailing"], token, before, after)


def build_split(split, seed, lex_en, lex_ru, exclude_keys=None):
    rng = random.Random(seed + (0 if split == "dev" else 1000003))
    b = SuiteBuilder(split, exclude_keys=exclude_keys)
    add_common_phrases(b, split, rng)
    add_short_isolated(b, split)
    add_short_context(b, split)
    add_technical(b, split)
    add_capitalization(b, split)
    add_kazakh(b, split)
    add_transliteration(b, split, lex_en, lex_ru)
    add_unknown(b, split, lex_en, lex_ru)
    add_mixed(b, split, rng)
    add_consecutive_runs(b, split, rng)
    add_rapid_typing(b, split, rng)
    return b


def validate_rows(builder):
    for row in builder.rows:
        split, category, length, flags, dir_, token, expected, before, after = row
        if len(row) != 9:
            raise ValueError("row does not have 9 columns")
        if split != builder.split:
            raise ValueError("wrong split column")
        if split not in ("dev", "sealed"):
            raise ValueError("bad split")
        if not token or not expected:
            raise ValueError("empty token/expected")
        if dir_ not in ("ToRu", "ToEn"):
            raise ValueError("bad direction")
        if not length.isdigit():
            raise ValueError("bad length")
        if len(before) > MAX_CONTEXT or len(after) > MAX_AFTER:
            raise ValueError("context too long")
        if any("\t" in col or "\n" in col or "\r" in col for col in row):
            raise ValueError("control character in row")
        flagset = set(flags.split(",")) if flags != "none" else set()
        if "valid" in flagset and "wrong" in flagset:
            raise ValueError("row is both valid and wrong")
        if "valid" in flagset and expected != token:
            raise ValueError("valid row must have expected == token")
        if "wrong" in flagset and expected == token:
            raise ValueError("wrong row must have expected != token")


def line_check(row):
    return "\t".join(row)


def load_excluded_content_keys(paths):
    """Read (dir, token, expected, before, after) keys from optional TSV files."""
    keys = set()
    for raw_path in paths:
        path = Path(raw_path)
        if not path.exists():
            print(f"warning: exclude file not found, skipping: {path}", file=sys.stderr)
            continue
        n = 0
        with open(path, "r", encoding="utf-8") as f:
            for line in f:
                if not line.strip() or line.startswith("#"):
                    continue
                cols = line.rstrip("\n").split("\t")
                if len(cols) < 9:
                    continue
                _, _cat, _len, _flags, dir_, token, expected, before, after = cols[:9]
                keys.add((dir_, token, expected, before, after))
                n += 1
        print(f"loaded {n} exclusion rows from {path}", file=sys.stderr)
    return keys


def validate_unknown_absent(builder, lex_en, lex_ru):
    for row in builder.rows:
        cat, token, expected = row[1], row[5], row[6]
        core = expected[:-1] if expected[-1:] in TRAILING else expected
        if cat in ("valid_unknown_en", "wrong_unknown_ru_to_en"):
            if in_lexicon(lex_en, core):
                raise ValueError(f"known EN word in unknown category: {cat} {core!r}")
        if cat in ("valid_unknown_ru", "wrong_unknown_en_to_ru"):
            if in_lexicon(lex_ru, core):
                raise ValueError(f"known RU word in unknown category: {cat} {core!r}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True,
                    help="output directory for special_dev.tsv and special_sealed.tsv")
    ap.add_argument("--seed", type=int, default=20261218)
    ap.add_argument("--lex-dir", default=str(DEFAULT_LEX_DIR),
                    help="directory containing en.lex and ru.lex "
                         "(default: <repo>/crates/lng-core/src/data)")
    ap.add_argument("--exclude-informal", nargs="*", default=None,
                    help="TSV files whose exact row content should be excluded "
                         "(default: <out>/informal_dev.tsv and "
                         "<out>/informal_sealed.tsv if present)")
    args = ap.parse_args()
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)

    lex_dir = Path(args.lex_dir)
    lex_en = load_lex_hashes(lex_dir / "en.lex")
    lex_ru = load_lex_hashes(lex_dir / "ru.lex")
    print(f"loaded lexicons: en={len(lex_en)} entries, ru={len(lex_ru)} entries "
          f"from {lex_dir}", file=sys.stderr)

    if args.exclude_informal is None:
        exclude_paths = [out / "informal_dev.tsv", out / "informal_sealed.tsv"]
    else:
        exclude_paths = [Path(p) for p in args.exclude_informal]
    exclude_keys = load_excluded_content_keys(exclude_paths)

    dev = build_split("dev", args.seed, lex_en, lex_ru, exclude_keys)
    sealed = build_split("sealed", args.seed, lex_en, lex_ru, exclude_keys)
    validate_rows(dev)
    validate_rows(sealed)
    validate_unknown_absent(dev, lex_en, lex_ru)
    validate_unknown_absent(sealed, lex_en, lex_ru)

    def row_keys(builder):
        return {
            (r[1], r[4], r[5], r[6], r[7], r[8]) for r in builder.rows
        }

    def content_keys(builder):
        return {
            (r[4], r[5], r[6], r[7], r[8]) for r in builder.rows
        }

    overlap = row_keys(dev) & row_keys(sealed)
    if overlap:
        sample = next(iter(overlap))
        raise SystemExit(f"cross-split duplicate rows: {len(overlap)} e.g. {sample!r}")
    content_overlap = content_keys(dev) & content_keys(sealed)
    if content_overlap:
        sample = next(iter(content_overlap))
        raise SystemExit(f"cross-split duplicate content rows: {len(content_overlap)} e.g. {sample!r}")

    header = "# split\tcategory\tlength\tflags\tdir\ttoken\texpected\tcontext_before\tcontext_after\n"
    for split, builder in (("dev", dev), ("sealed", sealed)):
        path = out / f"special_{split}.tsv"
        with open(path, "w", encoding="utf-8", newline="\n") as f:
            f.write(header)
            for row in builder.rows:
                f.write("\t".join(row) + "\n")
        print(f"{split}: {len(builder.rows)} rows -> {path}", file=sys.stderr)
        if builder.filtered:
            print(f"  excluded by --exclude-informal: {sum(builder.filtered.values())} rows "
                  f"{dict(sorted(builder.filtered.items()))}", file=sys.stderr)
        print(f"  counts: {dict(sorted(builder.counts.items()))}", file=sys.stderr)


if __name__ == "__main__":
    main()
