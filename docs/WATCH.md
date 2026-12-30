# Tandem Watch: horlogelink v1

Dunne, versleutelde link tussen één telefoon en één horloge over BLE, zonder Google-diensten op de telefoon. Het horloge is geen
lid van Tandem's circle en staat los van de bestaande BLE-hotspotroute. Koppelen en instellingen staan in Tandem op de telefoon
(een kaart tussen de apparaten op de startpagina; koppelen via Koppel een apparaat).

| Module | Wat |
| --- | --- |
| `android/watch-protocol` | berichten, versleuteling, koppelen, framing. Pure Kotlin, met tests |
| `android/watch-sleep` | ruwe sensoropslag, slaapanalyse, model, training, stappen. Pure Kotlin, met tests |
| `android/watch-sleep/training` | de scripts die het slaapmodel maken, met uitleg. Python, draait niet in de app |
| `android/watch` | de Wear OS-app (`nl.markmaaktmedia.tandem.watch`) |
| `android/app/.../watch` | de telefoonkant in Tandem: `WatchBridge`, meldingen, gesprekken, muziek, muis, stille slaap |
| `crates/tandem-core/src/health.rs` | slaap en trainingen van de telefoon naar de computers |

## Rollen en transport
- Telefoon: GATT-server, adverteert alleen als er geen horloge verbonden is.
- Horloge: GATT-client, scant op de service-UUID en verbindt opnieuw na elke onderbreking. Herkenning gaat met de sleutels,
  niet met het MAC-adres, want dat wisselt zonder bonding.
- Service `7b1e4a50-9c3d-4f6e-8a21-5d0c6e7f1a00`, horloge naar telefoon (write met antwoord) `...1a01`, telefoon naar
  horloge (notify) `...1a02`. MTU-verzoek 247, stukgrootte `(mtu - 3).coerceIn(20, 180)`.
- Chunk: 1 byte kop (bit 7 = laatste stuk, bit 0-6 = volgnummer). Een gat verbreekt de verbinding; herstel gaat via de
  synchronisatie na het herverbinden. Maximum 64 KiB per bericht.

## Stabiliteit
Dit zijn de regels die uit de review en de tests kwamen. Laat ze staan bij het overzetten.
- Eén notify tegelijk, wachten op `onNotificationSent`. Het horloge schrijft met antwoord en wacht op `onCharacteristicWrite`.
- Na elke fout `gatt.close()` en opnieuw met oplopende wachttijd (1,5, 2, 4, 8, 16, 30 s). De teller gaat pas terug als een
  link langer dan 30 s heeft gestaan. Scans blijven daarmee onder de grens van 5 starts per 30 s.
- **De verbinding overleeft een herstart van de telefoon-app.** Het horloge merkt dan niets en meldt zich niet opnieuw aan,
  terwijl de telefoon daarop wacht. Het horloge reageert daarom op `onServiceChanged`. De telefoon vergeet bovendien een
  verbinding die zich niet binnen 15 s aanmeldt, omdat `cancelConnection` zo'n geërfde verbinding niet altijd sluit.
- Ping elke 5 minuten vanaf het horloge, 20 s wachten op antwoord, anders opnieuw verbinden.
- Bluetooth uit en aan: de GATT-server wordt opnieuw geopend, de oude overleeft dat niet.
- Berichten worden pas versleuteld als ze de wachtrij verlaten, en `Call` haalt alles in.

## Accu
Wat de link en de app kosten, en hoe je het ziet (R-V18, tweede ronde, 0.3.32). Alles hieronder is een regel in `watch-protocol` met tests;
`WatchBleClient` voert hem uit.
- **Zoeken naar een telefoon die weg is** (`ScanPolicy`): de eerste minuut vol, dan gewoon, dan zuinig. Na een half uur zonder telefoon
  (thuisgelaten, uit, app gestopt) kijkt het horloge 30 s en rust daarna 2 minuten, een vijfde van de tijd. Het kijkt meteen weer als het
  scherm aangaat (hooguit een keer per minuut). Daarmee is een telefoon die terugkomt er na hooguit ongeveer 3 minuten weer, en meestal
  direct omdat iemand het horloge dan bekijkt.
- **Prioriteit van een rustige verbinding** (`LinkPriorityRules`): met het scherm uit en niets te doen vraagt het horloge de verbinding om
  `LOW_POWER` (100 tot 125 ms tussen pakketten in plaats van 30 tot 50 ms). Gebalanceerd zodra het scherm aangaat, 15 s na de laatste
  drukte, bij een stroom van 4 stukken binnen 2 s (een overdracht, een hoes, een update), de eerste 30 s van een verbinding, en snelst bij
  de muis. Een bericht met het scherm uit komt daardoor hooguit ongeveer een tiende seconde later aan. Valt de verbinding drie keer in een
  uur weg terwijl hij rust, dan blijft hij 12 uur gebalanceerd.
- **Het logboek** (`PowerLog`, `PowerTally`): per uur een regel in `power-YYYY-MM-DD.jsonl` in de map die `adb pull` bereikt
  (`/sdcard/Android/data/nl.markmaaktmedia.tandem.watch/files/power`, 14 dagen) en in `adb logcat -s TandemWatchPower`. Wat Tandem deed:
  wekmomenten per bron (`n`), tijden in seconden (`s`: verbinding, scannen, zuinige verbinding, versnellingsmeter, eigen hartslagmeting,
  live hartslag, opname, scherm, lader, om de pols) en berichten per soort (`in`, `out`), met de accu aan begin en eind van het uur
  (procent en microampere-uur). Zonder timer, wekker of wake lock: een uur wordt dichtgedaan door het eerste dat daarna gebeurt, en dat
  had het horloge al wakker gemaakt. Op het horloge zelf: Instellingen, Accu-logboek.

## Koppelen
Het horloge is een accessoire van deze ene telefoon, geen circle-lid. Het krijgt dus geen toegang tot bestanden, invoer of
andere apparaten.

1. Koppelen openen op telefoon en horloge. Het venster op de telefoon staat 2 minuten open.
2. Horloge stuurt `SHA-256(publieke sleutel + nonce)`, telefoon stuurt zijn X25519-sleutel, horloge onthult sleutel en nonce.
   Door die commitment kan iemand ertussen niet zoeken naar sleutels die dezelfde code geven.
3. Beide schermen tonen dezelfde zescijferige code, afgeleid van beide sleutels en de nonce. Pas na bevestiging op beide
   toestellen wordt de linksleutel opgeslagen, verpakt met de Android Keystore. `allowBackup` staat uit.

## Sessie
Elke verbinding: `Hello` met willekeurige bytes in beide richtingen, daarna HKDF over linksleutel en beide nonces (met versie
en rol in de info), met een eigen AES-256-GCM-sleutel per richting en een strikt oplopende teller. Mislukte authenticatie stopt
de poging; het horloge vraagt dan om opnieuw te koppelen.

## Berichten
Staat wordt gesynchroniseerd, niet gestreamd: na elke verbinding stuurt het horloge `SyncRequest` en antwoordt de telefoon met
`Call`, `NotificationSnapshot` (alleen sleutels), de losse meldingen en `MediaPlayers`. Alleen de nieuwste melding die nog niet
getoond is en jonger is dan 10 minuten trilt. Zo gaat er bij een onderbreking niets verloren en trilt er niets dubbel.

| Type | Bericht | Richting | Velden |
| --- | --- | --- | --- |
| 0x01 | SyncRequest | H naar T | |
| 0x02/03 | Ping, Pong | beide | id |
| 0x04 | Unpair | beide | |
| 0x10 | NotificationSnapshot | T naar H | keys |
| 0x11 | Notification | T naar H | key, app_id, app_name, title, text, sub_text?, ts, ongoing, silent, buttons (id, title, is_reply), otp?, progress? |
| 0x12 | NotificationRemoved | T naar H | key |
| 0x13 | NotificationAction | H naar T | key, button, reply?, dismiss |
| 0x14 | AppIcon | T naar H | app_id, image (ronde WebP van 96 bij 96, hooguit 6 KB; vóór de eerste melding van die app, per verbinding één keer) |
| 0x20 | Call | T naar H | null of: id, state, incoming, number?, name?, ts, muted |
| 0x21 | CallAction | H naar T | id, kind |
| 0x30 | MediaPlayers | T naar H | id, app, title, artist, album, playing, position_ms, duration_ms, art_key |
| 0x31 | MediaCommand | H naar T | player id, kind |
| 0x32 | MediaArt | T naar H | key, image (WebP van 152 bij 152, hooguit 6 KB; alleen als hij verandert), player id |
| 0x40 | FindDevice | beide | ring |
| 0x41 | DeviceBatteries | T naar H | id, name, level, charging per apparaat |
| 0x42 | WatchStatus | H naar T | level, charging |
| 0x43 | SleepMode | H naar T | on, asleep (achteraan, ontbreekt = asleep is on). Staat, geen opdracht: wordt na elke verbinding herhaald. `on` is een nacht in opname (ook vanaf bedtime mode), `asleep` is echt in slaap: alleen dat pauzeert muziek en vergrendelt computers |
| 0x44 | Ringing | beide | on |
| 0x49 | TryWakeBuzz | T naar H | een wektrilling, om te voelen hoe die is (ontwikkelaarspagina) |
| 0x50 | HealthRecord | H naar T | id, workout, start, eind, slaapminuten, wakker, wakker-momenten, efficiëntie, licht?, diep?, REM?, stukken (fase, seconden), hartslag gem?, laag?, hoog?, stappen |
| 0x51 | HealthAck | T naar H | id. Pas als het record veilig op de telefoon staat |
| 0x60 | AppVersion | H naar T | versionCode, versienaam, SHA-256 van het certificaat. Na elke verbinding |
| 0x61 | UpdateOffer | T naar H | versionCode, versienaam, grootte, SHA-256 van het bestand |
| 0x62 | UpdateWant | H naar T | versionCode, vanaf welke byte. Eén deel tegelijk |
| 0x63 | UpdatePart | T naar H | versionCode, positie, hooguit 16 KiB |
| 0x64 | UpdateState | H naar T | versionCode, stand (wacht op einde opname, installeert, tik nodig, mislukt, al bij), tekst van de installer |
| 0x70-75 | PointerTargets, PointerSession, PointerMove, PointerScroll, PointerClick, PointerKey | beide | muis en gyro, alleen achter de schakelaar in Tandem |
| 0x76 | MouseEnabled | beide | on. De muis aan of uit, op het horloge of in Tandem op de telefoon gezet |
| 0x77 | PointerButton | H naar T | knop omlaag of omhoog, om te slepen. De telefoon laat los als de sessie stopt. Alleen als `PointerTargets` achteraan `canHold` zegt |

Codering: compact binair formaat, geen CBOR, want de Rust-kern doet hier niet mee en BLE is smal. Velden worden alleen achteraan
toegevoegd en onbekende types genegeerd.

## De app op het horloge
Pagina's naast elkaar, met stipjes onderaan (`HorizontalPagerScaffold`, zit in Wear Compose):
- **Begin:** wat aandacht vraagt (verbinding, gevonden, een gesprek, toegang, koppelen, een opname), wat speelt, Vandaag (stappen,
  hartslag, de laatste nacht; een tik opent Gezondheid) en de batterijen van de andere apparaten.
- **Bediening:** muis, presentatie en telefoon zoeken.
- **Instellingen:** de schakelaars direct onder de titel: computer besturen (de telefoon bewaart die ook, dus alleen als hij verbonden
  is), snelheid en knijpen, hartslag de hele dag, slaap vanzelf herkennen, koppelen, en de versie.
- **Testen:** alleen in de `fast`- en debug-build: de knijptest, de Bluetooth-muistest en de wektrilling.

Naar rechts vegen op de eerste pagina sluit de app, zoals overal op het horloge.

## Bijwerken
De horloge-app gaat mee met de telefoon-app. Na elke verbinding zegt het horloge zijn versie en het certificaat waarmee het is
ondertekend (`AppVersion`). Is de telefoon nieuwer en hetzelfde ondertekend, dan haalt `WatchUpdater` de `Tandem-watch.apk` van de
release van precies zijn eigen versie, controleert de SHA-256, de pakketnaam, de versie en het certificaat, en biedt hem aan. Het
horloge vraagt de delen één voor één (`UpdateWant`, `UpdatePart`), zodat meldingen en gesprekken ertussen door kunnen; tijdens de muis
en een gesprek wacht de telefoon met het volgende deel. Het horloge bewaart wat binnen is, dus na een onderbreking gaat het verder
waar het was. 5,4 MB duurt over BLE zo'n vijf tot tien minuten.

`SelfUpdate` controleert het hele bestand en installeert met `PackageInstaller` zonder tik (`UPDATE_PACKAGES_WITHOUT_USER_ACTION`,
een app die zichzelf bijwerkt). Vraagt Android toch om een tik, dan komt er een melding op het horloge. Tijdens een opname van een
nacht of training wacht het: een installatie herstart de app. Na de installatie start `BootReceiver` de link weer
(`MY_PACKAGE_REPLACED`). Wat nooit kan, zoals een andere sleutel, wordt voor die versie niet opnieuw gevraagd; een weggetikte vraag
wel, bij de volgende verbinding, zonder het bestand opnieuw te sturen. Op de telefoon staat de stand op de pagina van het horloge.

**Eén keer met de hand:** een horloge met de `fast`-build (debug-sleutel) krijgt geen updates, want een release installeert daar niet
overheen. Overstappen naar de release kan alleen door de app te verwijderen en de release te installeren. Dat wist de koppeling (opnieuw
koppelen met de code), de toestemmingen voor gezondheid op het horloge, en records die de telefoon nog niet heeft bevestigd. Kijk dus
eerst of `HealthOutbox` leeg is. Dit pad is gebouwd en het protocol getest, maar nog niet op een echt horloge: de eerste echte test is
de update van 0.3.1 naar de versie daarna.

## De muis op het horloge
De aanwijzer volgt waar de onderarm wijst (`ArmPointer`, uit de game rotation vector): links en rechts is de onderarm die om de
verticaal draait, op en neer hem optillen, hoe de pols ook gedraaid staat; alleen de pols draaien beweegt niets. Het vasthouden van een
trillende hand en de snelheid (1024 pixels per achtste slag) komen uit WearMouse (github.com/ginkage/wearmouse, Apache License 2.0). De
eerdere aanwijzer volgde de assen van het horloge zelf, en ging scheef zodra de pols gedraaid was.

Knijpen (`PinchDetector`): een schok van 2 tot 9 m/s2 boven 16 Hz terwijl de pols langzamer draait dan 2,4 rad/s. Eén keer is de linkerknop,
twee keer binnen 300 ms de rechter. Afgesteld op een opname van 24 knijpen op het scherm gevraagd, de helft al bewegend: 21 gehoord, niets
met de hand stil, één keer tijdens bewegen. Een eigen trilling telt een halve seconde niet mee: die zag de oude versie als de volgende
knijp, en klikte zo vanzelf. Eén pols, twee opnames: een eerste afstelling. Naar rechts vegen sluit het muisscherm.
Een computer kan de muis openen (in de lucht of als tafelmuis, `PointerOpen` met `table`) en weer sluiten (`PointerClose`); het horloge meldt met `MouseState` wanneer het muisscherm open en dicht gaat, en voor welke computer, zodat die laat zien dat hij bestuurd wordt. De telefoon sluit het alleen voor de computer die bestuurd wordt.

Bluetooth uit: staat het uit op de telefoon, dan zegt de pagina van het horloge dat (met een knop om het aan te zetten), en zegt een computer "Bluetooth staat uit op" de telefoon in plaats van alleen dat het horloge weg is (`WatchStatus.bluetooth_off`). Staat het uit op het horloge zelf, dan zegt het beginscherm van het horloge dat. Daarvoor bleef alles zoeken, en leek een update de verbinding te breken.

Knijpen staat standaard aan, en de schakelaar staat altijd in de instellingen van het horloge: standaard uit was hij na elke nieuwe
installatie weg, en verborgen zolang de telefoon de muis niet toestond. Op tafel draait op en neer om: een hand die over tafel van je af
schuift, kantelt de onderarm omlaag, dus de aanwijzer ging omlaag waar een muis omhoog gaat.

Geluid afspelen op het horloge (eerder Zoek horloge; op elk apparaat heet het nu Geluid afspelen en Geluid stoppen): het bericht gaat in de wachtrij van de telefoon voor de rest, net als een gesprek, want achter hoesjes en de delen van een
update ging het horloge pas seconden later af. Het geluid zijn drie korte stijgende piepjes van 2 tot 3,6 kHz (`FindTone`), waar een klein
speakertje het hardst is, op het volle alarmvolume zolang het belt en daarna terug.


- Tik: klik. Twee vingers: rechtsklik. Vasthouden (300 ms): de linkerknop gaat omlaag en de arm sleept, optillen laat los. Vegen: pauzeren en weer verder. Tweemaal knijpen klikt ook.
- Zolang een vinger het scherm raakt en nog niet duidelijk is of het een tik of vasthouden wordt, staat de aanwijzer stil: de andere hand duwt het horloge een beetje, en een klik moet landen waar je mikte.
- Een telefoon zonder `canHold` (ouder dan 0.3.1) krijgt bij vasthouden de rechtsklik die het altijd was.
- De arm wordt sterk gladgestreken als hij langzaam beweegt en weinig als hij snel beweegt (`GyroPointer`): een hand trilt altijd een beetje, en dat is wat een langzame aanwijzer als schudden liet zien.
- De telefoon verdeelt elk stukje beweging van het horloge over de tijd tot het volgende (`PointerPacer`, 120 keer per seconde). Bluetooth brengt de beweging in ongelijke pakketjes, en de versnelling op de computer groeit met de grootte van een stukje: zonder dit werd een gelijkmatige draai een ongelijke snelheid.
- Beide kanten schrijven na een sessie een regel in de log met hoe gelijkmatig de stukjes kwamen: `adb logcat -s TandemWatch` op het horloge en de telefoon.

## Regels
- Gespreksgeluid blijft op de telefoon (of gaat met Universal Call naar een computer, zie `docs/PARITY.md`, nooit naar het horloge).
  Het horloge neemt op, weigert, zet stil en hangt op, en zegt eerlijk "Praat op je telefoon".
- Eenmalige codes komen niet op het horloge: de telefoon maskeert ze. Vanaf Android 15 verbergt het systeem zulke meldingen
  bovendien zelf voor apps als deze ("Sensitive notification content hidden").
- Meldingen zijn gewone Wear OS-meldingen. Ontkoppelen haalt ze van het horloge, en ook de bewaarde app-iconen.
- De player werkt als die van Drip: wat speelt staat vooraan, daarna wat als laatste speelde (`PlayerRules`), dus een pauze laat hem staan en de volgende uit de lijst van het systeem neemt het niet over. Hooguit drie players, elk met een eigen hoes; wisselen met de kleine hoesjes of door naar links te vegen, want naar rechts sluit een scherm op een horloge. Een keuze houdt op als die player weg is of als iets anders begint te spelen. Sluit een app zijn mediasessie echt af, dan is hij ook hier weg.
- Het horloge heeft een eigen mediasessie met wat de telefoon speelt (`PhoneMediaSession`). Daardoor behandelt Wear OS het als muziek op het horloge, met zijn eigen player en bediening; elke druk gaat naar de telefoon.
- Een sessie alleen is niet genoeg: de media-app van Wear OS kijkt pas als een `MediaStyle`-melding naar de sessie wijst. Die app zet dan het icoon op de wijzerplaat en een rij in de meldingen; tikken daarop opent de `sessionActivity`, gemeten op een Pixel Watch 2. Die wijst naar de standaard player, de knop in de app naar onze eigen. Een druk op afspelen of pauze telt meteen, op het scherm en in de sessie (`PlayerRules.pressed`): de telefoon bevestigt daarna, en blijft dat 4 seconden uit dan klopt het weer met wat de telefoon zegt. De melding zelf staat op de laagste belangrijkheid, anders staat de muziek twee keer in de lijst. Sinds 0.3.1 is ze ook een lopende activiteit (`androidx.wear:wear-ongoing`, met akkoord van Mark): Wear OS houdt haar dan uit de lijst met meldingen, waar de muziek bovenaan stond, en het icoon op de wijzerplaat blijft. De bibliotheek vult een eigen builder; wat ze toevoegt zijn alleen gegevens in de extras, die op de melding met `MediaStyle` worden gezet. Nog niet op het echte horloge bekeken. Het icoon is er alleen zolang er echt iets speelt: bij pauze haalt het systeem het weg, wat het bij elke player doet. De volumeknop gaat alleen tijdens het spelen naar de telefoon; bij pauze regelt hij het volume van het horloge.
- De spelers van computers komen via de telefoon op het horloge (`WatchBridge`, `PlayerRules.withComputers`): wat speelt staat vooraan, daarna de telefoon. Een druk gaat terug naar die computer, de kroon wordt daar het systeemvolume. Zonder hoes: die komt nog niet mee.
- Een seintje van een computer (`tandem notify "tekst"`) wordt een gewone melding op het horloge. Is het horloge er niet, dan komt hij op de telefoon. Per computer uit te zetten bij de instellingen van dat apparaat.
- Een sessie zonder titel of in de staat `NONE` telt niet als player. De NOS-app houdt er zo een open, en die stond na een herstart vooraan.
- Het app-icoon staat er als large icon: het small icon tekent Wear OS niet, en bovenaan blijft de naam "Tandem" met een klein badge. De naam vervangen (`android.substName`) negeert het horloge.
- De dienst die de verbinding openhoudt heeft geen kaart in de lijst. Hij geeft als tijd 1 op en dan weigert het systeem de melding als te oud (`Ignored enqueue for old` in logcat), terwijl de dienst gewoon foreground blijft. Stopt een latere Wear OS daarmee, dan komt alleen de kaart terug.

## Slaap en training
- Vanzelf beginnen (`SleepAutoDetector`, sinds 0.3.63): twee getuigen, wie het eerst is telt. De slaapherkenning van het horloge zelf
  (Health Services, `USER_ACTIVITY_ASLEEP`), en 25 minuten stil liggen voor een horloge dat niets zegt of laat is. Even wakker en weer
  in slaap is opnieuw in slaap vallen. Elk moment staat in `sleep/signals.txt` op het horloge, ook van wie tweede was. Hoe laat Health
  Services het doorgeeft staat nergens beschreven en is nog niet op een echt horloge gezien.
- Inslapen: een opname die vanzelf begon, startte nadat je een tijd stil lag. Die tijd telt nu als inslapen (wakker in bed),
  niet meer als lichte slaap: zo kwam elke nacht op 99% geslapen zonder inslaaptijd uit, waar Googles slaapscore op dezelfde pols een half
  uur telde. De nacht begint waar je ging liggen.
- Slaapscore: opgebouwd zoals die van Google, uit duur (40%), rust (45%: inslaaptijd, onrust, onderbrekingen en keer echt wakker) en diepe
  slaap met REM (15%). De nacht waarop Google 83 gaf (35 min inslapen, 30 min onrust, 13 min onderbrekingen in 2 keer) komt hier op 83.
  Wat het horloge niet ziet, telt niet: met 8 minuten wakker zoals het model die nacht zag, blijft het boven de 90. Daarom het afstemmen
  hieronder.
- Afstemmen op een andere app (Fitbit of Google op dezelfde pols): op de telefoon bij de ontwikkelaarsopties (Over en ontwikkelaar, Ontwikkelaar), Nachten van andere apps exporteren (de
  slaapfases van 30 dagen uit Health Connect), de ruwe nachten van het horloge ophalen met
  `adb pull /sdcard/Android/data/nl.markmaaktmedia.tandem.watch/files/raw/` (het horloge bewaart ze 30 dagen), en dan
  `./gradlew :watch-sleep:analyze --args="--compare other-apps-nights.csv --boosts 0.6,0.9,1.2,1.5 --transitions 0.2,0.4 raw/sleep-*.tws"`.
  Per paar gewichten: hoe vaak beide het per 30 seconden eens zijn over wakker of slaap (en kappa), en de delen van de nacht van beide.
  Deze bestanden zijn echte gegevens en komen nooit in de repo.
  Zonder export (Health Connect had nog geen nachten van Fitbit) laat `--sweep` per nacht zien wat het horloge van elke instelling maakt.
  Op de nacht van 9 november, waarop Google 43 minuten wakker zag in 2 keer echt wakker, zagen de oude gewichten (overgangen 0,4,
  wakker 0,6) 8 minuten in 1 keer. Getoetst op de 284 labnachten die het netwerk niet zag (`postproc.py` op `dump_k3`):

  | Overgangen, wakker | Kappa | Wakker tegen slaap | Minuten wakker, gemiddeld verschil | Nachten zonder wakker (echt 2%) | 9 nov |
  | --- | --- | --- | --- | --- | --- |
  | 0,4 en 0,6 (oud) | 0,557 | 0,616 | -5,3 | 32% | 8 min, 1 keer |
  | 0,3 en 1,0 (nu) | 0,549 | 0,581 | +0,6 | 16% | 17 min, 2 keer |
  | 0,25 en 1,4 | 0,536 | 0,531 | +10,1 | 4% | 38 min, 2 keer |

  0,3 en 1,0 staan nu in `SleepModel` en `train.py`: gemiddeld goed in het lab. De gewichten die Googles minuten haalden, zagen in het lab
  10 minuten te veel: een lab is de waarheid, een ander horloge niet. Met een export van meer nachten volgt een betere vergelijking.
- Inslapen in de opname zelf: de minuten tussen het begin van een opname en de eerste slaap (als het er hooguit vijftien zijn) tellen ook
  als inslapen, zodat de tijd tot vaste slaap niet op nul uitkomt.
- Slaapkwaliteit (`health_insights::quality_of`): de onderdelen die de slaapscore van Google laat zien, uit de stadia van de nacht, met Googles eigen grenzen waar die er zijn. Tijd tot vaste slaap: van het begin tot de eerste tien minuten slaap zonder wakker te worden (Google: tot het lichaam zich "settles"). Vaste slaap: slaap in stukken van minstens een half uur zonder wakker te worden (Google vraagt ook een rustige hartslag; die zit niet in de stadia). Onrust: keren wakker korter dan vijf minuten, tussen inslapen en de laatste keer wakker. Onderbrekingen: de minuten wakker in keren van vijf minuten of langer; keer echt wakker: hoeveel. De bereiken zijn van Tandem zelf, voor volwassenen, want Tandem kent geen leeftijd of geslacht: tijd tot vaste slaap 0 tot 30 minuten, vaste slaap 2,5 tot 5 uur, onrust 0 tot 25 minuten, onderbrekingen 0 tot 30 minuten, keer echt wakker 0 tot 1 (Google: "fewer than two is considered good").
- Delen met computers staat standaard uit, per computer. De schakelaars staan nu ook samen op de pagina Gezondheid van de telefoon, en een lege pagina Gezondheid op een computer zegt waar.
- Zacht wakker worden (standaard uit, `SmartWake`): tijdens een slaapopname begint het horloge 5 minuten voor de wekker op de telefoon aan één trilling zonder pauze (`WakeSwell`) die vier keer rustig op en neer gaat, elke golf een beetje hoger, en nooit boven ongeveer een kwart van wat de motor kan. Het is om je alvast een beetje wakker te maken; de wekker doet de rest. Tussen de punten loopt het zacht in en uit, zodat er nergens een schok in zit. Het stopt bij de wekker, als je op het horloge kijkt of als de opname van de nacht eindigt. De eerste versie trilde elke 30 seconden 7 seconden tot vol vermogen, een tweede zwol aan tot de helft; allebei te hard. Bij de ontwikkelaarsopties van de telefoon laat Zacht wakker worden voelen de vijf minuten in een halve minuut voelen. Nog niet getoetst op echte nachten.
- Health Connect (Android 14 en hoger, de API van het systeem, geen extra bibliotheek): importeren slaat over wat Tandem zelf schreef en wat het zelf al gemeten heeft, zodat niets dubbel telt. Nachten die een andere app ook mat, staan na een import naast elkaar. Wegschrijven staat standaard uit; de id van een record gaat mee, dus twee keer schrijven vervangt. Onze rusthartslag is de laagste van de nacht, wat Fitbit of Google daar zo noemen is een andere meting en dus niet te vergelijken.
- Op het horloge staat dit los van de rest: een eigen icoon "Tandem Health" uit dezelfde app (`HealthActivity`), zodat er geen tweede koppeling of update voor nodig is. "Health" alleen zou er twee keer staan, naast die van Google.
- Alles staat op een eigen pagina Gezondheid (`HealthPage` op de telefoon, een eigen onderdeel in de instellingen op de computers). Zonder horloge in de kring staat daar alleen de schakelaar "Ook zonder horloge tonen", per apparaat bewaard. De nachten zelf blijven bewaard als een horloge wordt ontkoppeld.
- Opnemen: versnellingsmeter op 25 Hz, hartslag, stappen, off-body en huidtemperatuur (als die toestemming er is), in batches uit de
  sensorhub zodat de processor kan slapen. Een bestand per sessie in de externe app-map (`Android/data/.../files/raw`), 30 dagen
  bewaard. Alleen daar kan een release-build een nacht over USB afgeven.
- De ruwe data blijft staan, zodat een betere analyse oude nachten opnieuw kan doorrekenen:
  `./gradlew :watch-sleep:analyze --args="nacht.tws"`.
- **Vanzelf starten en stoppen** (`SleepAutoDetector`, `AutoSleep`, uit te zetten op het horloge): tussen 21:00 en 11:00, om de pols,
  niet aan de lader, 25 minuten stil. Stopt bij 8 bewogen minuten binnen 12, of als het horloge af of aan de lader gaat. Een
  automatische opname die geen nacht blijkt, wordt weggegooid. Wie met de hand stopt, krijgt 3 uur geen nieuwe automatische start.
- **Fasen**: een klein BiGRU-netwerk (twee lagen, 48 per richting) op 19 kenmerken per 30 s uit hartslag en beweging, drie netten
  gemiddeld, daarna Viterbi met geleerde overgangen. Met de hand geschreven in Kotlin (`SleepModel`), dus zonder nieuwe afhankelijkheid;
  het model is een resource. `SleepModelTest` bewijst dat kenmerken en uitkomst per getal gelijk zijn aan die van Python.
- **Regels eromheen** (`SleepAnalyzer`): niet gedragen of 20 minuten geen hartslag en geen beweging telt niet als slaap. Fasen worden
  niet getoond als minder dan de helft van de nacht hartslag heeft: uit beweging alleen zou het gokken zijn.

### Wat het horloge niet geeft
De Pixel Watch 2 geeft een gewone app alleen bpm rond 0,5 Hz. PPG, ECG en losse hartslagen vragen
`com.google.pixelwatch.permission.READ_PRIVATE_SENSORS`, een recht dat alleen systeemapps krijgen. Daarom haalt dit model niet de
cijfers van onderzoek met losse hartslagen (Fonseca 2023: kappa 0,64).

### Hoe goed het is
Eerlijk gemeten: nachten van mensen die het model niet zag, 284 nachten van 78 mensen. Kappa, vier klassen (wakker, licht, diep, REM).
Deze cijfers komen uit de evaluatie in `training/`. "Alleen hartslag" is dezelfde training met dezelfde verdeling van mensen, met de
bewegingskenmerken op nul.

| Meting | Alleen hartslag | Met beweging |
| --- | --- | --- |
| Alle nachten, hele mensen apart gehouden | 0,546 | 0,554 |
| Mediaan per nacht | 0,563 | 0,564 |
| Wakker tegen slaap (twee klassen) | 0,578 | 0,623 |
| Alleen de nachten thuis | 0,550 | 0,557 |
| Alleen de nachten in een slaaplab | 0,515 | 0,528 |
| Getraind op nachten thuis, getest op nachten in een slaaplab | 0,514 | 0,543 |
| Idem, wakker tegen slaap | 0,443 | 0,513 |

| Fase, met beweging | Gevonden | Klopt | Mediane fout per nacht |
| --- | --- | --- | --- |
| Wakker | 57% | 77% | 11 min |
| Licht | 74% | 69% | 33 min |
| Diep | 69% | 71% | 23 min |
| REM | 70% | 68% | 26 min |

Beweging helpt vooral bij de vraag of iemand wakker is, en wanneer een model nachten uit een andere omgeving krijgt. Op de fasen zelf doet
het weinig: over alle nachten stijgt de kappa 0,008, en de mediane fout is voor licht, diep en REM 2 tot 3 minuten groter (wakker 2
kleiner). Getraind thuis en getest in het lab is die fout 2 tot 6 minuten groter, ook voor wakker. Elke variant is een keer gemeten, dus
zulke kleine verschillen kunnen ook toeval zijn. De meting gebruikt een net per deel; het model dat meegaat, middelt er drie over alle
nachten en is niet apart te meten.

De tabellen hierboven lezen de nacht met de geleerde overgangen zoals ze zijn. Dat streek bijna elk kort moment wakker weg: op 64% van de
nachten bleef geen minuut wakker over, terwijl dat er echt 2% zijn. Daarom tellen de overgangen in de app voor 0,4 mee en krijgt wakker er
0,6 bij (`SleepModel`), zonder de netwerken opnieuw te trainen. De getallen zijn gekozen uit een raster in `training/postproc.py`, midden in
een vlak gebied en dus niet afgesteld op een nacht. Op een echte nacht met een bevestigd moment wakker bleef dat moment nu staan, en kwam
er verder niets bij.

| Meting | Was | Nu | 95%-interval van het verschil, per persoon |
| --- | --- | --- | --- |
| Kappa, alle nachten | 0,554 | 0,557 | -0,001 tot +0,007 |
| Wakker tegen slaap | 0,623 | 0,616 | -0,021 tot +0,008 |
| Mediane fout in minuten wakker tijdens de nacht | 10 | 8 | -4,5 tot -1,5 |
| Nachten zonder een minuut wakker (echt 2%) | 64% | 32% | |
| Wakker gevonden, en klopt | 57%, 77% | 65%, 66% | |
| Getraind thuis, getest in het lab: kappa | 0,543 | 0,542 | -0,011 tot +0,008 |
| Idem, wakker tegen slaap | 0,513 | 0,532 | -0,008 tot +0,045 |
| Idem, nachten zonder een minuut wakker (echt 0%) | 68% | 45% | |

De prijs: in het lab wordt de mediane fout voor licht groter (44 naar 56 minuten) en die voor REM kleiner (30 naar 24). Korte momenten wakker
blijven gemist worden: het model ziet 2,1 wisselingen per uur waar het er echt 5,5 zijn, en schat de tijd wakker nog 5 minuten te laag.

Ter vergelijking: menselijke scorers onderling rond 0,76, commerciële wearables in onafhankelijke vergelijkingen rond 0,2 tot 0,5
(secundaire bronnen). Nog niet gemeten: hoe dit model het op de hartslag en beweging van de Pixel doet. Beide datasets komen van een
Apple Watch, en bij de Pixel is geen slaaplab.

### Naar de computers
`HealthRecord` gaat met een blijvende wachtrij (`HealthOutbox`) naar de telefoon, één tegelijk, en blijft staan tot `HealthAck`. De
telefoon geeft hem aan de core, en die geeft hem door aan de apparaten die de schakelaar aan hebben op hun pagina in Tandem op de
telefoon. **Standaard staat die uit**: hoe iemand sliep is niet voor elke Hub of gedeelde computer in een circle. Uitzetten laat dat
apparaat ze vergeten, ook als het op dat moment weg was. Gaat de telefoon of de computer zelf uit de circle, dan wist de computer wat
van die telefoon kwam, zodra hij dat hoort. Opslag `health.cbor`, hooguit 1500 records (de oudste gaan), berichten van hooguit 50 records.

### Naamsvermelding
Het model is getraind op twee open datasets onder ODC-BY 1.0:
- Walch O. et al., "Motion and heart rate from a wrist-worn wearable and labeled sleep from polysomnography" (`sleep-accel` 1.0.0,
  PhysioNet), Sleep 2019, doi 10.1093/sleep/zsz180.
- "A Multi-Night Instantaneous Heart Rate and Accelerometry Dataset with EEG Sleep Stage Labels" (`bidsleep-dataset` 1.0.1, PhysioNet).

## Teststand
Op twee eigen emulators (AOSP, API 35, virtuele Bluetooth), met de horloge-app op een telefoonimage:

| Onderdeel | Resultaat |
| --- | --- |
| Koppelen, "Klopt niet" stopt het | werkt |
| Meldingen, lange tekst, 15 tegelijk, weghalen, antwoorden, alles wissen | werkt |
| Oproep: opnemen, ophangen, weigeren, beller haakt af, stil, wakker bij uit scherm | werkt |
| Bluetooth telefoon of horloge uit en aan | terug 1 tot 2 s na aanzetten |
| Vijf keer snel achter elkaar | terug in 3 tot 17 s (wachttijd loopt op) |
| Horloge-app crasht, horloge herstart | terug in 3 en 7 s |
| Telefoon-app gekild (3x), telefoon-app bijgewerkt | terug in 4, 6, 17 s en 2 s |
| Wat veranderde tijdens een breuk | hersteld na herverbinden |
| Ontkoppelen vanaf beide kanten, telefoon vergeet horloge | werkt, horloge vraagt om opnieuw koppelen |

Ook op de emulators, met Tandem op de telefoon: zoeken, batterijen, stille slaap. En de hele keten met een verzonnen nacht: analyse op
het horloge, over virtuele Bluetooth naar de telefoon, met de schakelaar aan naar een aparte `Tandem Dev` op de Mac, daar op de pagina, en
met de schakelaar uit weer weg. Standaard kwam er niets aan. De regels staan ook in `crates/tandem-core/tests/health.rs`, met echte
engines over QUIC: alleen naar gekozen apparaten, inhalen na weg zijn, vergeten na uitzetten. De pagina op Windows en Linux is alleen
bekeken in de browser met `mock.js`.

Op de echte Pixel Watch 2 (Android 17), nog zonder telefoon: installeren, achtergronddienst, hartslag om de pols (0,52 Hz, ook met
het scherm uit), vanzelf starten en stoppen, en scrollen: bij 16 veegbewegingen 0,28% haperende beelden in de `fast`-build, tegen 22%
in debug. Daarom draait een test-horloge de `fast`-build (R8, ingekorte resources, debug-sleutel), geen debug. Sinds 0.3.0 hoort bij
elke versie een `Tandem-watch.apk` met de release-sleutel, dezelfde als de telefoon-app. Een `fast`-build installeert daar niet overheen:
wisselen van sleutel kan alleen door de app te verwijderen, en dat wist de gegevens op het horloge.

**Nog niet getest:** Bluetooth tussen het echte horloge en de Xperia, de muis in een echte computer, de kroon, pinch om de pols
(alleen op kunstmatige data afgesteld), een hele nacht, Doze en de batterij over een nacht. Een emulator bewijst niet dat de echte Bluetooth-stack zich hetzelfde gedraagt.

## Testdraaiboek echt horloge
Bouwen vanuit `android/`, met `ANDROID_HOME` en `JAVA_HOME` zoals in `AGENTS.md`:

```bash
./gradlew --console=plain -q :watch:assembleFast :app:assembleDebug
```

Installeren (horloge via de laadkabel, ADB-foutopsporing aan, serienummers uit `adb devices -l`):

```bash
adb -s HORLOGE install -r -g watch/build/outputs/apk/fast/watch-fast.apk
```

```bash
adb -s TELEFOON install -r app/build/outputs/apk/debug/app-debug.apk
```

Op de telefoon: Tandem openen, toestemmingen en meldingstoegang geven.

**Reset het horloge niet.** Na een reset wil het de eerste setup, en die lukt waarschijnlijk alleen met een Android-telefoon met
Google. Haal het om dezelfde reden niet weg uit een eventuele Pixel Watch-app.

Daarna, in deze volgorde:
1. Koppelen: op de telefoon Koppel een apparaat, Koppel een horloge; op het horloge "Pair with phone"; code vergelijken, op beide bevestigen.
2. Melding: kijken of hij trilt en er goed uitziet, antwoorden met het toetsenbord van het horloge.
3. Oproep: gebeld worden met het scherm uit. Scherm moet aangaan en trillen. Opnemen, ophangen, weigeren.
4. Media: muziek afspelen op de telefoon, bedienen vanaf het horloge.
5. Afstand: telefoon buiten bereik en weer terug. Bluetooth uit en aan op beide. Horloge herstarten. Telefoon herstarten.
6. Eén nacht om de pols: batterij begin en eind noteren, en of de link bleef staan.
7. Slaap op een computer: op de telefoon de pagina van die computer openen en "Slaap en trainingen" aanzetten.

```bash
adb -s HORLOGE shell dumpsys deviceidle whitelist +nl.markmaaktmedia.tandem.watch
```

Gebruik die regel alleen als de link in Doze wegvalt, en meld dat dan: het zegt iets over de batterij.

Ruwe nacht ophalen voor analyse:

```bash
adb -s HORLOGE pull /sdcard/Android/data/nl.markmaaktmedia.tandem.watch/files/raw/BESTAND.tws nacht.tws
```

Logs: `adb logcat -s TandemWatch:I TandemWatchTracking:I TandemHealth:I` op het horloge.

De knoppen "Pinch test" en "Wektrilling" zitten alleen in de `fast`- en debug-build van het horloge. De wektrilling kan ook vanaf de telefoon: Over en ontwikkelaar, Ontwikkelaar.

## Open punten
1. Accessoire in plaats van circle-lid: akkoord van Mark nodig.
2. Wear Compose is een nieuwe Gradle-afhankelijkheid: akkoord van Mark nodig.
3. De vaste service-UUID in de advertentie is herkenbaar in de buurt. Voor v1 aanvaardbaar.

## Later
Trainingen met GPS en de Garmin Forerunner 255 (zie `docs/ROADMAP.md`), weigeren met een sms, en Google-onderdelen op het horloge
uitschakelen via ADB zodra de link stabiel is.
