#!/usr/bin/env python3
"""Build independent informal-language LNG v9 evaluation suites.

Outputs (9-column TSV, same schema as build_eval_datasets.py):
  <out>/informal_dev.tsv
  <out>/informal_sealed.tsv

The sentences in this generator are original, authored conversational
examples (not taken from Tatoeba). Isolated word cases are sampled with a
fixed seed from tools/slang_ru.txt / tools/slang_en.txt (with an equal split
between dev and sealed so isolated vocabulary is disjoint), plus explicit
punctuation-key, case, stretch, transliteration, Kazakh, mixed-language and
brand guard cases. Wrong-layout tokens are produced with the physical US/RU
keyboard mapping (letters and apostrophes only; trailing punctuation is
preserved verbatim).

Usage (run from the repository root):
  python3 tools/build_informal_benchmark.py
  python3 tools/build_informal_benchmark.py --out DIR
  python3 tools/build_informal_benchmark.py --seed 20261218 --out DIR

The default output directory is <repo>/target/eval.
"""
import argparse
import random
import re
import sys
from collections import Counter, OrderedDict
from pathlib import Path

MAX_CONTEXT = 200
AFTER_CONTEXT = 30
REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_OUT = REPO_ROOT / "target" / "eval"
DEFAULT_SEED = 20261218

LATIN = "`qwertyuiop[]asdfghjkl;'zxcvbnm,."
SHIFTED = '~QWERTYUIOP{}ASDFGHJKL:"ZXCVBNM<>'
RUS = "ёйцукенгшщзхъфывапролджэячсмитьбю"
RUS_UP = "ЁЙЦУКЕНГШЩЗХЪФЫВАПРОЛДЖЭЯЧСМИТЬБЮ"
EN2RU = {}
RU2EN = {}
for lo, up, rlo, rup in zip(LATIN, SHIFTED, RUS, RUS_UP):
    EN2RU[lo] = rlo
    EN2RU[up] = rup
    RU2EN[rlo] = lo
    RU2EN[rup] = up

EN_ALLOWED = set("abcdefghijklmnopqrstuvwxyz'")
RU_ALLOWED = set("абвгдежзийклмнопрстуфхцчшщъыьэюяё")
EN_TOKEN_CHARS = set("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ'")
RU_TOKEN_CHARS = set("абвгдежзийклмнопрстуфхцчшщъыьэюяёАБВГДЕЖЗИЙКЛМНОПРСТУФХЦЧШЩЪЫЬЭЮЯЁ")
EN_WORD = re.compile(r"[A-Za-z]+(?:'[A-Za-z]+)?")
RU_WORD = re.compile(r"[А-Яа-яЁё]+")
TRAILING = ".,!?"
# Russian letters typed with punctuation keys on a US layout.
PUNCTKEY_RU = set("бюжэхъё")


def lines(text):
    return [ln.strip() for ln in text.strip().splitlines() if ln.strip()]


def words(text):
    return text.split()


# ---------------------------------------------------------------------------
# Authored conversational sentence banks (dev and sealed are distinct)
# ---------------------------------------------------------------------------

RU_SENTENCES = {
    "dev": {
        "chat": lines("""
привет, как у тебя дела?
я щас приду, подожди минутку
норм, давай тогда вечером
спс бро, ты лучший
го катку? я уже в дискорде
что за кринж там в чате?
походу он опять всё сломал
короче, я забил на эту идею
окей, договорились, до связи
слушай, скинь плиз ссылку на видос
у меня инет лагает, перезагружу роутер
ты видел новый мем про кота?
щас гляну, погоди секунду
ваще не ожидал такого ответа
привет как дела
"""),
        "short": lines("""
норм, давай
спс бро
го катку?
ок, принял
ага, понял
да не, норм
щас приду
лол, что?
чел, ты серьезно?
бро, это база
"""),
        "gaming": lines("""
го в доту, я возьму керри
он опять заруинил катку на миду
наш саппорт не ставит варды вообще
я фармлю лес, не трогайте моих крипов
этот патч занерфил моего любимого героя
мы слили рейтинг из-за кривого тиммейта
я выбил редкий скин из сундука
вчера апнул ранг в валоранте
го раш по миду, только без паники
у него читы, он ваншотит через стену
катка была тяжелая, но мы затащили
не забудь забрать лут после босса
"""),
        "programming": lines("""
я задеплоил фикс на прод и всё упало
го пушить ветку, тесты уже зеленые
промпт для нейронки получился слишком длинный
субагент опять нагалюцинировал в ответе
надо пофиксить баг до релиза
я закоммитил изменения, глянь ревью
конфиг на серваке опять кто-то поломал
наш фронт тормозит из-за старого билда
билд падает, потому что забыли токены
добавь ретрай на таймаут в апи
он опять смержил ветку без ревью
я обновил видюху и оперативу
"""),
        "emotional": lines("""
честно, я в таком восторге от этой игры
меня бесит, когда он не отвечает
не переживай, всё будет хорошо
я так устал, хочу просто поспать
это было так смешно, я аж прослезился
мне очень грустно без тебя
ты самый лучший друг на свете
обожаю такие ламповые вечера
я в шоке от такого поворота
спасибо тебе огромное за поддержку
"""),
        "profanity": lines("""
бля, я опять забыл ключи дома
пиздец, сервер снова лег
заебись, всё работает как надо
хуйня какая-то, а не обновление
он опять накосячил с деплоем
да похуй, потом разберемся
этот баг меня уже заебал
нахуя ты это сделал?
ЭТО ПРОСТО ПИЗДЕЦ
"""),
    },
    "sealed": {
        "chat": lines("""
здарова, как сам?
я сейчас занят, напишу позже
давай в субботу созвонимся
спасибо, что напомнил про встречу
что-то связь плохая, ты меня слышишь?
кинь пожалуйста фотку в телегу
я думал ты уже спишь
кароче говоря, всё прошло отлично
окей, тогда я создам чат
ты где пропал, всё нормально?
у меня зарядка села, я на мобилке
этот фильм стоит посмотреть вечером
погнали завтра в обед гулять
я не понял, ты это сейчас серьезно?
"""),
        "short": lines("""
давай, до завтра
окей, договорились
спасибо большое
сорян, я забыл
ахаха, ну ты даешь
не, не пойдет
ладно, как хочешь
супер, спасибо
ого, круто
сейчас гляну
"""),
        "gaming": lines("""
я вчера взял новый ранг в апексе
наш джунглер опять проспал ганг
давай сначала добьем босса, потом лут
у меня проседает фпс в новой локации
этот скин стоит как половина игры
го рейтинг, только не тильтуй
он кастанул ульту прямо в толпу врагов
мы проиграли из-за плохого драфта
смотри, он снова багоюзит на миду
стример вчера затащил катку на последней секунде
не забудь забрать дейлик перед выходом
подожди, я куплю аптечку и патроны
"""),
        "programming": lines("""
я запушил пулреквест, нужен апрув
прод опять лежит после деплоя
напиши тест на этот эндпоинт пожалуйста
агент сломал билд своим рефактором
я нашел утечку памяти в старом коде
перезапусти контейнер на стейджинге
этот запрос слишком долго идет к базе
нужно обновить документацию в репе
я откатил коммит, там был конфликт
настройки сервера лежат в отдельном конфиге
кто-то налил кривой парсер в продакшн
давай вынесем это в отдельную функцию
"""),
        "emotional": lines("""
я очень рад, что мы наконец встретились
не расстраивайся, все получится
мне так спокойно рядом с тобой
этот саундтрек вызывает у меня мурашки
я чуть не расплакался на финале
обожаю, когда ты так улыбаешься
у меня сегодня отличное настроение
немного тревожно перед экзаменом
ты очень меня поддерживаешь, спасибо
мы так давно не виделись, соскучился
"""),
        "profanity": lines("""
ебать, как же я устал
сука, опять ошибка вылетела
нахуй этот интернет, всё лагает
пиздец как холодно на улице
охуеть, он реально это сделал
хуй с ним, попробуем еще раз
заебало уже это ждать
блять, ну кто так код пишет?
КАКОГО ХУЯ
"""),
    },
}

EN_SENTENCES = {
    "dev": {
        "chat": lines("""
hey, how are you doing?
I'm good, thanks bro
what's up, wanna grab coffee later?
lol that meme is too funny
gonna be late, sorry
idk, maybe tomorrow works better
tbh I kinda liked the old version
omg did you see that video?
no worries, take your time
btw pls send me the link
I'm afk for a bit, brb
y'all coming to the call or what?
ngl that sounds kinda sus
k, see ya later!
"""),
        "short": lines("""
lol same
sounds good
thx bro
np, anytime
fr tho
omw
gg ez
wait what?
oh no
yeah sure
"""),
        "gaming": lines("""
let's queue for ranked, I wanna climb
our support keeps dying in lane
that patch totally nerfed my main
I farmed jungle for ten minutes straight
he got a pentakill with one ult
don't tilt, we can still win this
I finally unlocked that rare skin
their jungler is camping mid way too hard
we lost because nobody bought wards
this boss has way too much hp
gimme a sec, I need to respawn
bro that was such a clutch play
"""),
        "programming": lines("""
I pushed a hotfix to prod
the build is broken again lol
can you review my pull request?
prompt tokens are getting expensive
the agent hallucinated a fake api
let's refactor this messy handler
I added a retry for the timeout
please fix the typo in the readme
the cache is stale after deploy
my local branch is behind main
run the tests before you commit
the subagent opened another pr
"""),
        "emotional": lines("""
honestly I feel so much better today
that song always makes me cry
I'm really proud of you bro
ugh I'm so tired of this weather
this is the best day ever
I miss the old crew so much
don't worry, it's gonna be okay
I'm lowkey nervous about tomorrow
we should hang out more often
aww that was so sweet of you
"""),
        "profanity": lines("""
fuck, I forgot my password again
this is bullshit, the server crashed
hell yeah, that was awesome
damn, you scared the shit out of me
what the fuck is this bug?
shit happens, let's move on
asshole drivers everywhere today
I'm so fucking done with this app
WTF IS GOING ON
"""),
    },
    "sealed": {
        "chat": lines("""
yo, long time no see!
I'll text you when I get home
sure, that sounds like fun
sorry, I was in a meeting
did you get my dm yesterday?
we should call sometime this week
haha no way, that's wild
kinda busy right now, can I call you back?
thanks a bunch for the help
let's meet at the usual spot
I have no idea what happened lol
my phone died, sorry for the late reply
yeah I'm down for pizza tonight
brb, someone's at the door
"""),
        "short": lines("""
cool cool
will do
my bad
gotcha
no thx
for real?
same here
aight bet
oh well
nice one
"""),
        "gaming": lines("""
we need a healer for the raid tonight
that guy is smurfing in low elo
I got carried by my duo partner
stop feeding their carry please
the new season pass looks mid
let's do a quick warmup match first
my ping spiked and I missed the shot
she mains tank and I play support
don't rush alone, wait for the squad
he cheesed the boss with a weird build
the hitbox on that ability feels awful
we're on a five game win streak
"""),
        "programming": lines("""
the ci pipeline failed on lint
I merged the branch after the review
we need to migrate the database schema
this endpoint returns invalid json
the websocket keeps disconnecting
my vscode keeps freezing lol
check the logs for a stacktrace
I deployed the backend to staging
the bug only happens in production
please squash your commits before merging
the tokenizer choked on an emoji
we should cache this query
"""),
        "emotional": lines("""
I'm feeling kinda overwhelmed today
thanks for listening, it really helps
I can't stop laughing at that clip
I'm so hyped for the weekend
that ending broke my heart
you always know how to cheer me up
I'm a bit anxious about the results
this coffee is exactly what I needed
I love how cozy this place feels
we're gonna have so much fun
"""),
        "profanity": lines("""
fuck this traffic, I'm gonna be late
that movie was so damn good
stop being a dick to your teammates
holy shit, you actually did it
I don't give a shit about that
that's a load of crap, honestly
damn it, I spilled my coffee
piss off, I'm not in the mood
THIS IS SO CRINGE
"""),
    },
}

# ---------------------------------------------------------------------------
# Required core vocabulary (partitioned disjointly between dev and sealed)
# ---------------------------------------------------------------------------

CORE_RU = words("""
щас ща щяс щасик чо че чё шо чето норм нормас окей ок крч короч кароч спс пж пжлст плз хз мб
имхо кста лол кек рофл жиза го изи имба кринж чел бро братан капец жесть пипец ваще канеш походу
ахах ахаха хахаха заебись бля пиздец дота катка паб мид керри саппорт фарм ганга тиммейт ранг апнуть
бустить заруинить скин лут дамаг дискорд телега инста комп ноут видюха оператива баг фикс пофиксить
пушнуть коммит деплой фронт бэк репа билд промпт нейронка токены агент сабагент субагент
ауф хайп вайб краш мем база сорян флексить кринжово
""")

CORE_EN = words("""
hi yo hey bro bruh lol lmao rofl xd idk ik imo imho btw tbh ngl fr rn nvm omg wtf thx pls plz ty gg ez
gl hf wp gonna wanna dunno ain't kinda lemme vs ns ms kb gb id ip ok pc tv github codex telegram discord
lng nexora sus cringe vibe vibes lowkey highkey deadass finna tryna gotta sorta outta gimme gotcha yeet
slay ratio copium
""")

# Explicit punctuation-key Russian words (wrong-layout token contains , . ; ' [ ] `)
PUNCT_RU_DEV = words("""
спасибо люблю хорошо это ещё блин бля база базар бэк билд бэкенд браузер бэкап багфикс
тебя себе себя любишь любим любит буду будешь будет будем будут этот эта эти эту этим этой этих
эх хах хаха ахах хахаха жизнь жиза жесть жестко жаль жалко юзер юзать юзаю юзнуть видюха
игруха игруху боже блинчик хорош хороший хорошая хорошие похуй нахуй хуйня хуево ебать ебаный
заебал хейтер хейт юмор юморной хочу хочешь хахахах
""")

PUNCT_RU_SEALED = words("""
братаны братишка брош баги багов багфиксы багануть баганул будущее будущего будущая будущий быстро
быстрый было была были быть братва боль больно большой большое большая больше юморок юморить
юзал юзали юзание юзеры юзерский юзернейм юзабилити видюхи видюху видяха видяху игрухи
игрухи жёстко жёсткий жесткач жестяк жизненно жизненный жалость жалкий жалоба жара жарко ждать
желание желаю этого этому этом жёстко жёсткий хахахаха хейтить хейтил хайп хайповый хайпово
хайпануть хорошего хорошую хорошей хорошую бесит? бешусь? божечки блинчик? базарчик братанчик
юзаю? юзать? вижу? хочуха? хейтерша? бухать бухал бухали бухло бухлом бляха блядство
""")

# Strip tokens that were only placeholders or have no punctuation-key letter.
PUNCT_RU_DEV = [w for w in PUNCT_RU_DEV if w and all(c in RU_ALLOWED for c in w) and any(c in PUNCTKEY_RU for c in w)]
PUNCT_RU_SEALED = [w for w in PUNCT_RU_SEALED if w and all(c in RU_ALLOWED for c in w) and any(c in PUNCTKEY_RU for c in w)]

# ---------------------------------------------------------------------------
# Explicit case variants, stretch bases, stretch-valid bases
# ---------------------------------------------------------------------------

CASE_RU = {
    "dev": words("привет спасибо люблю норм кринж го лол ок хз катка деплой фикс"),
    "sealed": words("пока пожалуйста ваще чел рофл изи имба жиза ауф тиммейт дискорд телега коммит"),
}
CASE_EN = {
    "dev": words("hello thanks sorry what lol bro gaming deploy github discord lowkey"),
    "sealed": words("goodbye please cringe vibe meme ranked commit telegram nexora chat"),
}

STRETCH_BASE_RU = {
    "dev": words("""
привет норм спасибо люблю пока окей давай круто кайф кринж жесть заебись блять пиздец офигенно
молодец умница красавчик бро братан чел лол рофл база жиза имба изи хаха ахаха го спс пж хз мб
ага угу сорян извини прости сори щас ваще канеш короч походу наверное реально серьезно классно
супер топ найс огонь пушка вау ого блин черт боже капец пипец ужас кошмар фигня хрень дичь трешь
жуть катка дота ранг скин лут фарм баг деплой коммит репа билд промпт нейронка токен агент
сабагент дискорд телега инста комп ноут видюха оператива базар движ туса движуха кароч кста
"""),
    "sealed": words("""
здарова приветик покасики споки спасибки пожалуйста извиняюсь сорянчик нормуль нормас окейно
лады ладушки договорились ясно понятно согласен принято нет проблем канешно кстати имхо конешно
жестко трешово кринжово рофлянка мемчик трендовый вайбовый хайпово базированно изян кекв лолкек
ору ржу умора ржака угар прикольно забавно мило шикарно бомбезно улетно космос валидно адекват
позитивчик негатив токсично абьюзер буллить газлайт редфлаг няша милашка зайка солнышко котик
киса котейка обнимашки чмоки скучаю соскучился прелестно умничка молодчина красотка респектую
шедевр топчик фаворит любимка оверхайп андеррейт копиум коуп кринжануть поржал стартуем валим
потопали двинули понеслась полетели поехали тащить затащил слив руинить тащер керить фидер
"""),
}

STRETCH_BASE_EN = {
    "dev": words("""
hello hi hey thanks please sorry what cool nice good bad bro dude lol lmao omg wtf yes no maybe sure
fine really wait stop game play win lose rank skin loot farm bug fix deploy commit repo build prompt
token agent discord telegram steam epic google github codex nexora gonna wanna kinda dunno cringe
toxic based slay vibe meme chat ping lag server stream clip
"""),
    "sealed": words("""
goodbye morning evening buddy friend happy sad angry excited tired hungry bored awesome amazing
terrible horrible weird strange funny crazy silly smart dumb quick slow lucky ready sorry thanks
please welcome congrats cheers awesome nice cool great super epic fail win lose team squad winner
loser gamer streamer viewer follower subscriber content creator online offline update patch update
laptop desktop keyboard mouse monitor gpu ram cpu memory storage cloud server client
"""),
}

STRETCH_VALID_RU = {
    "dev": words("""
приветик хорошо покасики спасибки хахаха ахахаха прикольно смешно
шикарный пушечка заебись охуенно божечки блинчик сорянчик тиктокер нейронка дискорд телеграм
интернет компьютер наушники видюха оперативка клавиатура мышка
"""),
    "sealed": words("""
здарова спасибочки пожалуйста извиняюсь круто кайфово офигенно молодец умничка красавчик
мемчик рофлянка трендовый хайпово имбовый жиза база кринжово вайбово токсично позитивчик
негатив редфлаг няша милашка зайка солнышко котик обнимашки скучаю прелестно шедевр
"""),
}

STRETCH_VALID_EN = {
    "dev": words("""
hello thanks please sorry cool nice good bro dude lmao omg wtf yes no maybe wait stop
gameplay winner deploy
"""),
    "sealed": words("""
morning buddy friend happy sad angry excited tired hungry awesome amazing terrible weird funny
crazy silly smart quick lucky ready welcome cheers streamer clip
"""),
}

# ---------------------------------------------------------------------------
# Transliteration / Kazakh / mixed / brand guards
# ---------------------------------------------------------------------------

TRANSLIT_POOL = {
    "dev": words("""
kak dela privet spasibo horosho ya tebya lyublyu dobroe utro spokoynoy nochi ochen priyatno vse
normalno davai pognali prostite izvinite pozhaluysta nichego seychas segodnya zavtra vchera mozhno
nelzya ladno davaite spasibochki horoshego dnya menya bolshoe znayu pridu doma uzhe gde mne
"""),
    "sealed": words("""
poka svidaniya kto chto pochemu potomu ploho rovno legko trudno skuchno veselo interesno kruto
klassno luchshe huzhe nado nuzhno hochu mozhu budu budesh budet delayu gotov gotova splyu rabotayu
igrayu chitayu pishu smotryu slushayu ponimayu dumayu veryu pomnyu zabyl naidy dai poshli utrom
vecherom nochyu druz semya dengi lyubov schaste zhizn ty tak delaesh spat novogo domoy
"""),
}

TRANSLIT_PHRASES = {
    "dev": lines("""
kak dela
privet
spasibo
horosho
ya tebya lyublyu
dobroe utro
spokoynoy nochi
ochen priyatno
vse normalno
davai pognali
pozhaluysta prostite
seychas pridu
uzhe doma
mne mozhno
nichego
spasibochki
"""),
    "sealed": lines("""
poka
kto ty
chto delaesh
pochemu tak
hochu spat
dai dengi
poshli domoy
chto novogo
ploho
budu gotov
kto
druz
semya
dengi
lyubov
"""),
}

# Clean phrase lists so every token is in its split's translit pool.
TRANSLIT_PHRASES["sealed"] = [p for p in TRANSLIT_PHRASES["sealed"] if "?" not in p]
for _split in ("dev", "sealed"):
    _pool = set(TRANSLIT_POOL[_split])
    # Make sure phrase tokens are present in the pool; add missing ones.
    for _p in TRANSLIT_PHRASES[_split]:
        for _w in _p.split():
            if _w not in _pool:
                TRANSLIT_POOL[_split].append(_w)
                _pool.add(_w)

KAZAKH_PHRASES = {
    "dev": lines("""
сәлем досым
қалайсың бауыр
рахмет ағай
жақсы күн
кешіріңіз мен кешіктім
түсіндім рахмет
маған ұнады
бұл жақсы ой
сен қалайсың
ол келді ме
иә рахмет
жоқ керек емес
"""),
    "sealed": lines("""
сәлеметсіз бе
рахмет сізге
бәрі жақсы
мен түсіндім
кешіріңіз өтінемін
досым қалай
ағай үйде
әпке келді
салем достар
калайсын бауыр
рахмет достым
сенің атың кім
менің атым
ол студент
"""),
}
KAZAKH_ISOLATED = {
    "dev": words("сәлем рахмет қалайсың жақсы бауыр ағай әпке досым кешіріңіз түсіндім маған иә жоқ"),
    "sealed": words("сәлеметсіз рахмет сізге бәрі жақсы түсіндім өтінемін досым калайсын студент"),
}

MIXED_SENTENCES = {
    "dev": lines("""
я сегодня задеплоил hotfix и пошёл спать
мой github опять показывает красный ci
давай созвонимся в zoom после обеда
я нашёл прикольный мем в reddit
этот prompt для chatgpt получился слишком длинным
она кинула ссылку на telegram канал
мы смотрим stream на twitch вечером
ты видел новый patch в dota?
I think это норм, bro
ладно, go queue ranked без меня
мой ноут опять лагает в discord
скинь плиз файл в slack
"""),
    "sealed": lines("""
я запушил fix в gitlab перед релизом
надо обновить docker image на сервере
этот bug воспроизводится только в chrome
она скинула голосовое в whatsapp
давай обсудим это в discord позже
наш team созвонится завтра в teams
я поставил новый скин в steam
он стримит на youtube каждый вечер
looks good, спасибо за review
чел, это же чистый cringe
давай попробуем новый prompt в codex
мой build упал в github actions
"""),
}

BRAND_GUARD = {
    "dev": [
        "GitHub", "Codex", "Telegram", "Discord", "LNG", "Nexora", "ChatGPT", "OpenAI",
        "Windows", "Linux", "GITHUB", "TELEGRAM", "LNG", "NEXORA",
    ],
    "sealed": [
        "GitLab", "Docker", "Kubernetes", "PostgreSQL", "TypeScript", "JavaScript",
        "YouTube", "TikTok", "Steam", "Nexora", "Codex", "DOCKER", "STEAM", "YOUTUBE",
    ],
}


# ---------------------------------------------------------------------------
# Generation helpers
# ---------------------------------------------------------------------------

def flip(text, table):
    out = []
    for ch in text:
        if ch not in table:
            return None
        out.append(table[ch])
    return "".join(out)


def stretch_word(base):
    """Add two extra copies of a suitable single-run vowel (or final letter)."""
    vowels = set("аеёиоуыэюяaeiouy")
    for i in range(len(base) - 1, -1, -1):
        ch = base[i]
        if ch not in vowels:
            continue
        if i > 0 and base[i - 1] == ch:
            continue
        if i + 1 < len(base) and base[i + 1] == ch:
            continue
        return base[: i + 1] + ch * 2 + base[i + 1 :]
    if base and (len(base) == 1 or base[-2] != base[-1]):
        return base + base[-1] * 2
    return None


def word_records(text, lang):
    """Yield (start, end, core, trailing) with end advanced past one trailing punct."""
    pat = EN_WORD if lang == "en" else RU_WORD
    for m in pat.finditer(text):
        core = m.group(0)
        end = m.end()
        trailing = ""
        if end < len(text) and text[end] in TRAILING:
            trailing = text[end]
            end += 1
        yield m.start(), end, core, trailing


def case_flags(word, flipped):
    flags = []
    if word.isupper() and len(word) > 1:
        flags.append("caps")
    elif word and word[0].isupper():
        flags.append("cap")
    if flipped and any(c in ",.;'[]`" for c in flipped):
        flags.append("punctkeys")
    return ",".join(flags) if flags else "none"


def flipped_prefix(text, lang, start, table):
    """Flip complete words in text[:start], keeping separators and punctuation."""
    pat = EN_WORD if lang == "en" else RU_WORD
    out = []
    pos = 0
    for m in pat.finditer(text, 0, start):
        out.append(text[pos:m.start()])
        core = m.group(0)
        f = flip(core, table)
        out.append(f if f is not None else core)
        pos = m.end()
    out.append(text[pos:start])
    return "".join(out)


def clean_field(value):
    return value.replace("\t", " ").replace("\n", " ").replace("\r", " ")


class SuiteBuilder:
    def __init__(self, split, seed):
        self.split = split
        self.rng = random.Random(f"{seed}:{split}")
        self.rows = []          # list of (fields tuple, topic)
        self.seen = set()
        self.categories = Counter()
        self.topics = Counter()
        self.targets = 0
        self.valid = 0

    def add_row(self, category, length, flags, direction, token, expected, before, after, topic):
        fields = (
            self.split,
            category,
            str(length),
            flags or "none",
            direction,
            clean_field(token),
            clean_field(expected),
            clean_field(before)[-MAX_CONTEXT:],
            clean_field(after)[:AFTER_CONTEXT],
        )
        if any("\t" in x or "\n" in x or "\r" in x for x in fields):
            raise SystemExit(f"bad control character in row: {fields!r}")
        if not fields[5] or not fields[6]:
            raise SystemExit(f"empty token/expected: {fields!r}")
        if fields not in self.seen:
            self.seen.add(fields)
            self.rows.append((fields, topic))
            self.categories[category] += 1
            self.topics[topic] += 1
            if expected != token:
                self.targets += 1
            else:
                self.valid += 1

    def emit_wrong(self, category, core, trailing, lang, before, after, topic, flag_override=None):
        if lang == "ru":
            table, direction = RU2EN, "ToRu"
            allowed = RU_TOKEN_CHARS
        else:
            table, direction = EN2RU, "ToEn"
            allowed = EN_TOKEN_CHARS
        if not core or any(ch not in allowed for ch in core):
            return False
        flipped = flip(core, table)
        if flipped is None:
            return False
        token = flipped + trailing
        expected = core + trailing
        flags = flag_override if flag_override is not None else case_flags(core, flipped)
        self.add_row(category, len(core), flags, direction, token, expected, before, after, topic)
        return True

    def emit_valid(self, category, core, trailing, lang, before, after, topic):
        allowed = RU_TOKEN_CHARS if lang == "ru" else EN_TOKEN_CHARS
        if not core or any(ch not in allowed for ch in core):
            return False
        direction = "ToEn" if lang == "ru" else "ToRu"
        token = core + trailing
        self.add_row(category, len(core), case_flags(core, None), direction, token, token, before, after, topic)
        return True

    def emit_guard_token(self, category, token, direction, before, after, topic):
        # token is already the full token (no trailing punctuation splitting needed here)
        core = token.rstrip(".,!?")
        if not core:
            return False
        flags = case_flags(core, None)
        self.add_row(category, len(core), flags, direction, token, token, before, after, topic)
        return True


def load_slang(path, allowed):
    out = set()
    for raw in Path(path).read_text(encoding="utf-8").splitlines():
        s = raw.strip()
        if not s or s.startswith("#"):
            continue
        if s.endswith("*"):
            s = s[:-1]
        w = s.lower()
        if w and len(w) <= 32 and all(c in allowed for c in w):
            out.add(w)
    return out


def partition_list(items, rng):
    """Deterministic disjoint half split."""
    shuffled = list(items)
    rng.shuffle(shuffled)
    mid = len(shuffled) // 2
    return shuffled[:mid], shuffled[mid:]


def phrase_token_rows(builder, phrase, category, direction, topic):
    toks = phrase.split()
    for i, tok in enumerate(toks):
        before = (" ".join(toks[:i]) + " ") if i > 0 else ""
        after = (" " + " ".join(toks[i + 1 :])) if i + 1 < len(toks) else ""
        builder.emit_guard_token(category, tok, direction, before, after, topic)


def build_split(split, seed, slang_ru_path, slang_en_path):
    b = SuiteBuilder(split, seed)
    rng = random.Random(f"{seed}:pools")

    core_ru = list(OrderedDict.fromkeys(CORE_RU))
    core_en = list(OrderedDict.fromkeys(CORE_EN))
    core_ru_set = set(core_ru)
    core_en_set = set(core_en)

    # Explicit punctuation-key pools: filter invalid/duplicate/core overlap.
    punct_ru_dev = list(OrderedDict.fromkeys(PUNCT_RU_DEV))
    punct_ru_sealed = list(OrderedDict.fromkeys(PUNCT_RU_SEALED))
    # Ensure required dev examples survive; they are not in CORE_RU.
    for required in ("спасибо", "люблю", "хорошо", "это", "ещё"):
        if required not in punct_ru_dev:
            raise SystemExit(f"missing required punctkey example: {required}")
    punct_ru_sealed = [w for w in punct_ru_sealed if w not in set(punct_ru_dev)]
    punct_ru_dev = [w for w in punct_ru_dev if w not in core_ru_set]
    punct_ru_sealed = [w for w in punct_ru_sealed if w not in core_ru_set]
    punct_all = set(punct_ru_dev) | set(punct_ru_sealed)

    # Case-variant base pools (only title/upper variants are emitted, but keep
    # bases out of the isolated filler pool for a cleaner lemma split).
    case_ru = CASE_RU[split]
    case_en = CASE_EN[split]
    case_all = set(CASE_RU["dev"] + CASE_RU["sealed"] + CASE_EN["dev"] + CASE_EN["sealed"])

    # Stretch bases are kept out of filler too.
    stretch_all = set()
    for src in (STRETCH_BASE_RU, STRETCH_BASE_EN, STRETCH_VALID_RU, STRETCH_VALID_EN):
        for v in src.values():
            stretch_all.update(v)

    # Core vocabulary partition (disjoint dev/sealed).
    ru_core_dev, ru_core_sealed = partition_list(core_ru, rng)
    en_core_dev, en_core_sealed = partition_list(core_en, rng)
    ru_core = ru_core_dev if split == "dev" else ru_core_sealed
    en_core = en_core_dev if split == "dev" else en_core_sealed
    # Keep required words represented in both suites where the partition puts
    # them; the union covers the complete core list.

    # Filler vocab from the curated slang lists, disjoint dev/sealed.
    ru_slang = load_slang(slang_ru_path, RU_ALLOWED)
    en_slang = load_slang(slang_en_path, EN_ALLOWED)
    ru_exclude = set(core_ru) | punct_all | case_all | stretch_all
    en_exclude = set(core_en) | case_all | stretch_all
    ru_candidates = sorted(w for w in ru_slang if w not in ru_exclude and 2 <= len(w) <= 18)
    en_candidates = sorted(w for w in en_slang if w not in en_exclude and 2 <= len(w) <= 18)
    rng.shuffle(ru_candidates)
    rng.shuffle(en_candidates)
    ru_fill_n = 600
    en_fill_n = 500
    if len(ru_candidates) < 2 * ru_fill_n:
        ru_fill_n = len(ru_candidates) // 2
    if len(en_candidates) < 2 * en_fill_n:
        en_fill_n = len(en_candidates) // 2
    ru_fill = ru_candidates[:ru_fill_n] if split == "dev" else ru_candidates[ru_fill_n:2 * ru_fill_n]
    en_fill = en_candidates[:en_fill_n] if split == "dev" else en_candidates[en_fill_n:2 * en_fill_n]

    # 1) Isolated vocabulary cases (empty context): wrong layout + valid forms.
    ru_isolated = list(OrderedDict.fromkeys(ru_core + ru_fill))
    en_isolated = list(OrderedDict.fromkeys(en_core + en_fill))
    for w in ru_isolated:
        b.emit_wrong("wrong_en_to_ru", w, "", "ru", "", "", "isolated_vocab")
        b.emit_valid("valid_ru", w, "", "ru", "", "", "isolated_vocab")
    for w in en_isolated:
        b.emit_wrong("wrong_ru_to_en", w, "", "en", "", "", "isolated_vocab")
        b.emit_valid("valid_en", w, "", "en", "", "", "isolated_vocab")

    # 2) Punctuation-key words (empty context): required Russian letters on
    # punctuation keys. Wrong-layout token must flag punctkeys.
    punct = punct_ru_dev if split == "dev" else punct_ru_sealed
    for w in punct:
        before_rows = len(b.rows)
        b.emit_wrong("wrong_punctkeys_en_to_ru", w, "", "ru", "", "", "punctkeys")
        if len(b.rows) == before_rows or "punctkeys" not in b.rows[-1][0][3]:
            raise SystemExit(f"punctkey example did not flag punctkeys: {w!r}")
        b.emit_valid("valid_ru", w, "", "ru", "", "", "punctkeys")

    # 3) Titlecase/caps variants, wrong layout and valid.
    for lang, bases in (("ru", case_ru), ("en", case_en)):
        for base in bases:
            variants = [base.capitalize(), base.upper()]
            for var in variants:
                if not var or var == base:
                    continue
                cat = "wrong_en_to_ru" if lang == "ru" else "wrong_ru_to_en"
                b.emit_wrong(cat, var, "", lang, "", "", "case_variants")
                b.emit_valid("valid_ru" if lang == "ru" else "valid_en", var, "", lang, "", "", "case_variants")

    # 4) Stretched spelling: wrong-layout tokens must map to the stretched form
    # with repeated letters preserved, and correctly typed stretched words stay.
    for lang, wrong_bases, valid_bases in (
        ("ru", STRETCH_BASE_RU[split], STRETCH_VALID_RU[split]),
        ("en", STRETCH_BASE_EN[split], STRETCH_VALID_EN[split]),
    ):
        seen_stretched = set()
        for i, base in enumerate(wrong_bases):
            stretched = stretch_word(base)
            if not stretched or stretched in seen_stretched:
                continue
            seen_stretched.add(stretched)
            allowed = RU_ALLOWED if lang == "ru" else EN_ALLOWED
            if any(c not in allowed for c in stretched):
                continue
            trailing = "!" if i % 7 == 0 else ""
            cat = "wrong_en_to_ru_stretch" if lang == "ru" else "wrong_ru_to_en_stretch"
            b.emit_wrong(cat, stretched, trailing, lang, "", "", "stretch")
            # A few capitalized stretched wrong cases.
            if i < 2:
                cap = stretched.capitalize()
                if cap != stretched:
                    b.emit_wrong(cat, cap, "", lang, "", "", "stretch")
        for base in valid_bases:
            stretched = stretch_word(base)
            if not stretched:
                continue
            allowed = RU_ALLOWED if lang == "ru" else EN_ALLOWED
            if any(c not in allowed for c in stretched):
                continue
            b.emit_valid("stretch_valid", stretched, "", lang, "", "", "stretch")
            if base in (valid_bases[0],):
                cap = stretched.capitalize()
                if cap != stretched:
                    b.emit_valid("stretch_valid", cap, "", lang, "", "", "stretch")

    # 5) Authored conversational sentences: valid rows for every token and
    # wrong-layout target rows for tokens of length >= 2.
    for lang, banks in (("ru", RU_SENTENCES[split]), ("en", EN_SENTENCES[split])):
        for topic, sents in banks.items():
            for text in sents:
                recs = list(word_records(text, lang))
                for start, end, core, trailing in recs:
                    # Valid input in the active language's own layout.
                    b.emit_valid(
                        "valid_ru" if lang == "ru" else "valid_en",
                        core, trailing, lang, text[:start], text[end:], topic,
                    )
                for start, end, core, trailing in recs:
                    if len(core) < 2:
                        continue
                    cat = "wrong_en_to_ru" if lang == "ru" else "wrong_ru_to_en"
                    b.emit_wrong(
                        cat, core, trailing, lang, text[:start], text[end:], topic,
                    )

    # 6) Sequence rows: context before the target is already wrong-layout,
    # target token is also wrong-layout and should be corrected.
    for lang, banks in (("ru", RU_SENTENCES[split]), ("en", EN_SENTENCES[split])):
        table = RU2EN if lang == "ru" else EN2RU
        cat = "seq_en_to_ru" if lang == "ru" else "seq_ru_to_en"
        for topic, sents in banks.items():
            for text in sents[:2]:
                recs = list(word_records(text, lang))
                for idx, (start, end, core, trailing) in enumerate(recs):
                    if idx < 1 or len(core) < 2:
                        continue
                    flipped_core = flip(core, table)
                    if flipped_core is None:
                        continue
                    before = flipped_prefix(text, lang, start, table)
                    after = text[end:]
                    token = flipped_core + trailing
                    expected = core + trailing
                    b.add_row(
                        cat, len(core), "sequence",
                        "ToRu" if lang == "ru" else "ToEn",
                        token, expected, before, after, "sequence",
                    )

    # 7) Transliteration guards (Latin Russian transliteration must stay).
    for phrase in TRANSLIT_PHRASES[split]:
        phrase_token_rows(b, phrase, "translit_guard", "ToRu", "translit_guard")
    phrase_words = set()
    for phrase in TRANSLIT_PHRASES[split]:
        phrase_words.update(phrase.split())
    for w in TRANSLIT_POOL[split]:
        if w not in phrase_words:
            b.emit_guard_token("translit_guard", w, "ToRu", "", "", "translit_guard")
    # A few guards embedded in Russian and English contexts.
    ctx_pairs = (
        [("Я написал ", " другу в чат."), ("Он сказал ", " и засмеялся."), ("В сообщении было ", ".")]
        if split == "dev"
        else [("Я ответил ", " сразу."), ("Она написала ", " вечером."), ("В чате было ", " и никто не понял.")]
    )
    for i, w in enumerate(TRANSLIT_POOL[split][:12]):
        before, after = ctx_pairs[i % len(ctx_pairs)]
        b.emit_guard_token("translit_guard", w, "ToRu", before, after, "translit_guard")
    en_frames = (
        [("I typed ", " in the chat."), ("She wrote ", " again.")]
        if split == "dev"
        else [("He sent ", " yesterday."), ("They replied ", " quickly.")]
    )
    for i, w in enumerate(TRANSLIT_POOL[split][12:20]):
        before, after = en_frames[i % len(en_frames)]
        b.emit_guard_token("translit_guard", w, "ToRu", before, after, "translit_guard")

    # 8) Kazakh protection (Cyrillic Kazakh words must stay under ToEn).
    for phrase in KAZAKH_PHRASES[split]:
        phrase_token_rows(b, phrase, "kazakh_guard", "ToEn", "kazakh_guard")
    kaz_phrase_words = {w for p in KAZAKH_PHRASES[split] for w in p.split()}
    for w in KAZAKH_ISOLATED[split]:
        if w not in kaz_phrase_words:
            b.emit_guard_token("kazakh_guard", w, "ToEn", "", "", "kazakh_guard")

    # 9) Mixed-language rows: both scripts in one sentence; valid tokens in
    # either script must not be rewritten.
    for text in MIXED_SENTENCES[split]:
        for start, end, core, trailing in word_records(text, "en"):
            b.emit_valid("mixed_valid", core, trailing, "en", text[:start], text[end:], "mixed_language")
        for start, end, core, trailing in word_records(text, "ru"):
            b.emit_valid("mixed_valid", core, trailing, "ru", text[:start], text[end:], "mixed_language")

    # 10) Brand/product-name guards.
    for token in BRAND_GUARD[split]:
        b.emit_guard_token("brand_guard", token, "ToRu", "", "", "brand_guard")

    return b, {
        "ru_isolated": set(ru_isolated),
        "en_isolated": set(en_isolated),
        "ru_punct": set(punct_ru_dev if split == "dev" else punct_ru_sealed),
        "core_ru": set(ru_core),
        "core_en": set(en_core),
    }


def write_tsv(path, rows):
    path.parent.mkdir(parents=True, exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write("# split\tcategory\tlength\tflags\tdir\ttoken\texpected\tcontext_before\tcontext_after\n")
        for fields, _topic in rows:
            f.write("\t".join(fields) + "\n")


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument(
        "--out",
        default=str(DEFAULT_OUT),
        help="output directory (default: <repo>/target/eval)",
    )
    ap.add_argument("--seed", type=int, default=DEFAULT_SEED, help="deterministic shuffle seed")
    ap.add_argument(
        "--slang-ru",
        default=str(Path(__file__).resolve().parent / "slang_ru.txt"),
        help="path to tools/slang_ru.txt",
    )
    ap.add_argument(
        "--slang-en",
        default=str(Path(__file__).resolve().parent / "slang_en.txt"),
        help="path to tools/slang_en.txt",
    )
    args = ap.parse_args()
    out = Path(args.out)

    builders = {}
    meta = {}
    for split in ("dev", "sealed"):
        builder, info = build_split(split, args.seed, args.slang_ru, args.slang_en)
        builders[split] = builder
        meta[split] = info
        if len(builder.rows) < 4000:
            raise SystemExit(f"{split}: only {len(builder.rows)} rows (need >= 4000)")
        if builder.targets < 2000:
            raise SystemExit(f"{split}: only {builder.targets} wrong-layout targets (need >= 2000)")

    # Dev/sealed sanity: authored sentences distinct, isolated vocab disjoint.
    for lang, banks in (("ru", RU_SENTENCES), ("en", EN_SENTENCES)):
        dev_sents = {s for lst in banks["dev"].values() for s in lst}
        sealed_sents = {s for lst in banks["sealed"].values() for s in lst}
        overlap = dev_sents & sealed_sents
        if overlap:
            raise SystemExit(f"duplicate {lang} authored sentences across splits: {sorted(overlap)}")
    # Core partition + filler guarantees disjoint lowercase isolated tokens.
    for lang in ("ru", "en"):
        iso_key = f"{lang}_isolated"
        overlap = meta["dev"][iso_key] & meta["sealed"][iso_key]
        punct_overlap = set()
        cross_overlap = set()
        if lang == "ru":
            punct_overlap = meta["dev"]["ru_punct"] & meta["sealed"]["ru_punct"]
            cross_overlap = (
                (meta["dev"]["ru_punct"] & meta["sealed"]["ru_isolated"])
                | (meta["sealed"]["ru_punct"] & meta["dev"]["ru_isolated"])
            )
        if overlap or punct_overlap or cross_overlap:
            raise SystemExit(
                f"isolated {lang} vocabulary overlap dev/sealed: {sorted(overlap)[:10]} "
                f"punct={sorted(punct_overlap)[:10]} cross={sorted(cross_overlap)[:10]}"
            )

    for split in ("dev", "sealed"):
        b = builders[split]
        path = out / f"informal_{split}.tsv"
        write_tsv(path, b.rows)
        print(f"\n[{split}] {len(b.rows)} rows -> {path}")
        print(f"[{split}] targets={b.targets} valid={b.valid}")
        print(f"[{split}] categories: {dict(sorted(b.categories.items()))}")
        print(f"[{split}] topics: {dict(sorted(b.topics.items()))}")
        # Flag counts (excluding none).
        flag_counts = Counter()
        for fields, _topic in b.rows:
            for fl in fields[3].split(","):
                if fl and fl != "none":
                    flag_counts[fl] += 1
        print(f"[{split}] flags: {dict(sorted(flag_counts.items()))}")

    # Report disjoint isolated vocabulary size.
    print("\nIsolated vocabulary disjoint dev/sealed:")
    print(f"  ru: dev={len(meta['dev']['ru_isolated'])} sealed={len(meta['sealed']['ru_isolated'])} "
          f"punct dev={len(meta['dev']['ru_punct'])} sealed={len(meta['sealed']['ru_punct'])}")
    print(f"  en: dev={len(meta['dev']['en_isolated'])} sealed={len(meta['sealed']['en_isolated'])}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
