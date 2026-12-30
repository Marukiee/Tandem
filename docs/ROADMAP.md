# Volgende fase

Alles wat nog niet af is, op volgorde van aanpak. Begin bovenaan. Een punt is pas af als het op echte
toestellen is gezien, niet alleen gecompileerd. Zie CLAUDE.md voor de werkwijze en de agentregels.

## Controle 2026-12

Gelezen op 2026-12-06 op main `698d3594` (v0.3.54), door reviewers per onderdeel; elke ernstige en middelzware vondst is daarna
nagelezen in de code voordat er iets aan veranderd is. Per punt: nummer, waar (`bestand:regel`, regelnummers van die commit), wat
er mis is, ernst (ernstig, middel, klein), zekerheid (zeker, waarschijnlijk, vermoeden), wie het kan misbruiken (a: een vreemde op
het netwerk of in de buurt, b: een apparaat in de kring dat liegt of gestolen is, c: een ander programma of een andere gebruiker
op hetzelfde apparaat, d: een verwijderd apparaat of de horlogelink) en de stand (gefixt met commit en test, open, of bewust zo en
voor Mark). De volledige teksten met code staan niet in de repo. Korte paden als in het hoofdstuk hieronder (`K/` kern, `M/` Mac,
`T/` en `W/` Linux en Windows, `A/` Android), plus `H/` = `android/watch/src/main/java/nl/markmaaktmedia/tandem/watch/` (de
horloge-app, niet de `W/` van Windows) en `P/` = `android/watch-protocol/src/main/kotlin/nl/markmaaktmedia/tandem/watch/`.

**Stand 2026-12-06, avond:** wat gefixt is staat op main en is uitgebracht in 0.3.55. Alles is gebouwd met een test die zonder
de fix faalt waar dat kon, en niets is op een echt toestel gezien (zie `docs/TESTLIJST.md`). Tellingen: kern 558 tests,
Android-app 313, horlogeprotocol 254, Linux- en Windows-app 136 plus 24, Mac-logica 71.

### C-K. Kern: vertrouwen en netwerk

**Ernstig:**

- **KV-1. Een zelfgarantie van een vreemde sleutel wordt bij de volgende start de wortel van de kring** (zeker, b).
  `K/circle.rs:229`. `merge` bewaart elke geldig getekende verklaring, ook `Add(X door X)` met `seq` 0, en die sorteert voor de
  echte start. Na een herstart is X wortel en overleeft toegang het verwijderen van wie hem plantte, of de kring van een apparaat
  wordt overschreven met een kring van één. Voorstel: zelfgarantie die niet van de wortel is weigeren en de wortel opslaan. Stand:
  Gefixt in `d802684c`, tests in `K/circle.rs` en `K/session.rs`.
- **KV-2. Een apparaat dat verwijderd wordt kan zijn eigen verwijdering ongedaan maken** (zeker, d). `K/circle.rs:393`. De
  schrijver kiest `seq`; een verwijderd apparaat tekent `Remove(A)` met lage `seq`, wint bij wederzijds verwijderen en A is eruit
  (met de hand uitgewerkt, niet gedraaid). Kan op de open verbinding van 600 ms (`K/engine.rs:1160`) of via een apparaat dat de
  verwijdering nog niet hoorde. Voorstel: niets horen van wie niet meer in `peers` staat. Stand: Deels gefixt in `d802684c` (test
  `a_device_that_was_removed_is_no_longer_listened_to`): een verwijderd apparaat wordt op zijn open verbinding niet meer gehoord.
  De regel zelf (bij wederzijds verwijderen wint de laagste teller, en die kiest de schrijver) staat nog; via een apparaat dat de
  verwijdering nog niet hoorde kan het nog. Voorstel voor Mark: bij wederzijds verwijderen wint het apparaat dat het eerst in de
  kring kwam.
- **KV-3. Een apparaat dat zijn stroom niet leest legt sturen naar iedereen en zijn eigen verwijdering stil** (zeker voor het pad,
  b). `K/engine.rs:1045`. Na 256 berichten zonder flow-credit wacht elke `send_to` eeuwig: `broadcast`, `gossip` en `register`
  hangen en `remove_device` komt niet bij `sync_peers()`, dus het verwijderde apparaat blijft verbonden. Voorstel: `send_to` met
  een timeout en de verbinding sluiten. Stand: Gefixt in `47be6889`, test
  `a_device_that_stops_reading_does_not_hold_up_the_others_or_its_own_removal`.
- **KV-4. Inactief-merken: elk lid kan apparaten voorgoed uitzetten en alle verbindingen breken** (zeker, b). `K/inactive.rs:32`.
  Een merk is niet getekend; `seq: u64::MAX` is nooit te verslaan, `set` rekent dan `MAX + 1` (paniek in debug, wrap in release),
  en merken voor onbekende apparaten groeien tot de lijst boven 8 MiB komt: dan weigert elke nieuwe verbinding het eerste bericht,
  ook na een herstart. Voorstel: alleen merken van leden, een per lid, grens op `seq`, `saturating_add`. Stand: Gefixt in
  `75eb8f51`, tests in het bestand zelf.
- **KV-5. Eén verklaring met een enorme `seq` bevriest de kring** (zeker, b). `K/circle.rs:243`. `next_seq` neemt de hoogste `seq`
  van alles wat is opgeslagen; na `u64::MAX` wordt elke nieuwe verklaring overal genegeerd en `remove_device` geeft toch Ok.
  Voorstel: `next_seq` alleen uit verklaringen die tellen, met `checked_add`. Stand: Gefixt in `d802684c`, tests in `K/circle.rs`
  en `K/session.rs`.
- **KV-6. De verklaringenopslag loopt vol met verklaringen van vreemden; bij 1024 wordt elke wijziging stil weggelaten** (zeker,
  b). `K/circle.rs:28`. Eén `CircleSync` van zo'n 170 KB vult de opslag overal; daarna slaat `remove` niets op maar meldt Ok en
  koppelen mislukt. Voorstel: verklaringen van nooit toegelaten auteurs weggooien, `Err` als `insert` mislukt. Stand: Gefixt in
  `d802684c`, tests in `K/circle.rs` en `K/session.rs`.

**Middel:**

- **KV-7. Een vreemde kan alle 16 accepteerplekken bezetten** (zeker, a). `K/engine.rs:1455`. Wie een handshake afrondt met ALPN
  `tandem-pair/1` en geen stroom opent houdt een plek vast (`accept_bi` zonder tijdslimiet); 16 zulke verbindingen en ook eigen
  apparaten komen er niet meer in. Voorstel: `timeout` van 10 s om alles tot de vertrouwensbeslissing. Stand: Gefixt in `db60d2fc`
  (tests in `K/pairing.rs`): zonder koppelcode wordt een verbinding op de koppelprotocollen meteen gesloten, en het wachten op de
  eerste stroom heeft een tijdslimiet. De grote vensters voor een verbinding die nog niemand vertrouwt zijn open.
- **KV-8. De permissiepoort (P6) dekt maar een deel van wat een apparaat een ander kan laten doen** (zeker, b). `K/trust.rs:153`.
  Alles buiten `needed_for` komt voor elk niveau door: `MicRequest`, `ShareText` (klembord en link openen, ook met de
  klembordschakelaar uit), `UnpairWatch`, `Hotspot`, `KeepAwake`, `SetSoundMode`, `MediaCommand`, `BackupAsk`. Voorstel: die onder
  `Permission::Control` en `ShareText` onder Klembord. Stand: Deels gefixt in `db60d2fc` (test in `tests/trust.rs`): de microfoon
  aanzetten, luisteren naar het kantgeluid en een schakelaar op afstand omzetten vragen nu de permissie Bediening. De rest (welk
  bericht achter welke permissie hoort) is bewust zo, voor Mark.
- **KV-9. `tandemd run` drukt klembord, gedeelde tekst, toetsen, bellers en meldingstitels af** (zeker, c).
  `crates/tandemd/src/main.rs:718`. Alles staat leesbaar in `docker logs` of het journal: een gekopieerd wachtwoord staat maanden
  in het log van de Hub. Voorstel: alleen "klembord van X (n tekens)", de inhoud met `--show-content`. Stand: Gefixt in
  `ccb79a22`.
- **KV-10. Een `CircleSync` wordt onder het schrijfslot van de kring nagekeken, zonder grens** (zeker voor het pad, tijd geschat,
  b). `K/session.rs:554`. Een frame van 8 MiB is zo'n 49.000 verklaringen met elk een handtekeningcontrole: seconden CPU met
  `circle.write()` vast. Voorstel: meer dan `MAX_STATEMENTS` weigeren en handtekeningen voor het slot nakijken. Stand: Deels:
  hooguit 4096 verklaringen per bericht worden nagekeken (`d802684c`); het nakijken gebeurt nog onder het slot.
- **KV-11. Het uurlijkse kenmerk op mDNS en Bluetooth voorkomt volgen niet** (zeker, a). `K/discovery.rs:22`. Het kenmerk is een
  hash van id en uur zonder geheim; wie één keer verbindt kent het id en rekent alle komende kenmerken uit. De belofte in
  `docs/SECURITY.md` klopt dus niet. Voorstel: het kenmerk afleiden uit iets dat alleen de kring kent, en tot dan SECURITY.md
  eerlijk maken. Stand: Open.
- **KV-12. Een onbekend bericht wordt een tweede keer als boom ingelezen: 8 MiB kan honderden MiB kosten** (waarschijnlijk, b).
  `K/proto.rs:1054`. `decode_msg` leest bij elke fout het frame opnieuw als `ciborium::Value` (zo'n 32 bytes per element,
  schatting). Voorstel: alleen de buitenste sleutel lezen of `IgnoredAny`. Stand: Open.
- **KV-13. Een kringbestand dat niet decodeert stopt de engine, en een kring zonder dit apparaat wordt overschreven** (zeker, geen
  aanvaller). `K/engine.rs:230`. Eén afwijkend veld of beschadigd bestand en `Engine::start` faalt voor altijd; "ik ben geen lid"
  gooit de oude verklaringen meteen weg (maakt KV-1 definitief). Voorstel: het bestand opzij zetten (`circle.cbor.bad-<tijd>`) en
  voor overschrijven een kopie bewaren. Stand: Gefixt in `db60d2fc`: een bestand dat niet te lezen is wordt bewaard als
  `circle.cbor.broken` en het apparaat start alleen; een kring zonder dit apparaat wordt bewaard als `circle.cbor.replaced` voor
  hij vervangen wordt.

**Klein:**

- **KV-14. Een vreemde kan alle koppelaanbiedingen opmaken** (zeker, a). `K/pairing.rs:386`. Voorstel: pogingen per bronadres
  tellen en een QR-poging niet tegen de code. Stand: Open.
- **KV-15. Koppelen met een getypte code is te vertragen met valse aankondigingen** (zeker voor de lijst, waarschijnlijk voor de
  vertraging, a). `K/pairing.rs:176`. `open_pairings` groeit onbegrensd en stille nepaankondigers laten de persoon tot 15 s per
  stuk wachten. Voorstel: hooguit 32 items, tegelijk proberen, 4 s per stuk. Stand: Open.
- **KV-16. Een lid dat accepteert maar nooit hallo zegt wordt elke 5 s gebeld** (zeker, b). `K/session.rs:118`. Voorstel: 10 s
  `timeout` om `establish_*` en een mislukte opzet als mislukte poging tellen. Stand: Deels gefixt in `db60d2fc`: het hallo op een
  nieuwe verbinding heeft 15 seconden. Dat een lid dat niets zegt elke 5 seconden opnieuw gebeld wordt is open.
- **KV-17. De datamap en wat naast de opslag staat is leesbaar voor andere gebruikers** (zeker voor de code, waarschijnlijk voor
  de blootstelling, c). `K/store.rs:21`. Voorstel: `Store::new` zet 0700 op de map. Stand: Open.
- **KV-18. Verklaringen die niet zijn opgeslagen worden toch doorgegeven** (zeker, b). `K/session.rs:559`. Voorstel: alleen
  gossippen wat `merge` opsloeg. Stand: Gefixt in `d802684c`, tests in `K/circle.rs` en `K/session.rs`.
- **KV-19. Slotvolgorde kring en instellingen verschilt tussen twee plekken** (vermoeden, geen aanvaller). `K/engine.rs:1084`.
  Voorstel: in `on_share_offer` eerst de kring lezen. Stand: Open.
- **KV-20. Adressen zijn te sturen met valse mDNS-records en `Introduce`** (waarschijnlijk, a en b). `K/engine.rs:1746`. Wie een
  apparaat-id kent duwt met 12 verzonnen adressen de echte uit het adresboek; de telefoon belt op rommel (niets lekt). Voorstel:
  een adres dat ooit werkte niet uitduwen, een geforceerde poging per minuut. Stand: Open.
- **KV-21. De Focus-teller heeft hetzelfde gat als de andere tellers** (zeker, b). `K/focus.rs:48`. Een `Focus` met `seq:
  u64::MAX` is voor altijd de nieuwste: Focus-sync is dood tot `focus.cbor` overal weg is; `name` heeft geen grens. Voorstel:
  `saturating_add`, `seq` begrenzen, `name` op 64 tekens. Stand: Gefixt in `75eb8f51`, tests in het bestand zelf.
- **KV-22. `find`: wisselen van netwerknaam geeft per status een gesynct schrijven** (zeker, b). `K/find.rs:78`. Voorstel: hooguit
  een schrijf per paar seconden. Stand: Open.
- **KV-23. Bestandsnamen: omgekeerde tekst blijft staan, te lange namen, twee bestanden kunnen elkaar overschrijven** (zeker voor
  de code, b). `K/platform.rs:60`. `sanitize_name` laat U+202E staan, 180 tekens kunnen 720 bytes zijn (grens 255) en
  `unique_path` kijkt en hernoemt daarna. Voorstel: onzichtbare tekens weg, op 200 bytes knippen, `create_new` in een lus. Stand:
  Open.
- **KV-24. `tandemd`: een tab of regeleinde in een argument breekt de lijn naar de daemon** (zeker, geen aanvaller).
  `crates/tandemd/src/main.rs:626`. Voorstel: argumenten als een JSON-lijst per regel. Stand: Open.
- **KV-25. `tandemd` kiest een apparaat op naam, en elk lid kan elk apparaat elke naam geven** (zeker, b).
  `crates/tandemd/src/main.rs:227`. Voorstel: lege naam weigeren, het gekozen id tonen. Stand: Open.
- **KV-26. Lokaal kanaal op Windows: geen tijdslimiet, gewone vergelijking, poortbestand blijft na een crash** (waarschijnlijk,
  c). `K/local.rs:18`. Elk account kan verbindingen openhouden; na een crash kan een ander account de poort nemen en de volgende
  opdracht ontvangen. Voorstel: 5 s timeout, hooguit 32 verbindingen, constante-tijdvergelijking, proces-id in het poortbestand.
  Stand: Open.
- **KV-27. Bluetooth: het id van de afzender staat leesbaar in elk frame, sleutels van verwijderde apparaten blijven** (zeker voor
  de code, a). `K/ble.rs:96`. Voorstel: een draaiende tag en een `forget_device(id)`. Stand: Open.
- **KV-28. Getallen van een ander apparaat gaan ongecontroleerd naar de apps: NaN in de aanwijzer, maten in de indeling** (zeker
  dat de kern het doorlaat, vermoeden voor de apps, b). `K/pointer_share.rs:98`. `along: NaN` blijft NaN door `clamp`; een maat
  bij de grootste i32 loopt over in `place`. Voorstel: niet-eindige floats laten vallen, maten op 32.768. Stand: Gefixt in
  `75eb8f51`, tests in het bestand zelf.
- **KV-29. `side.rs`: een frequentie van bijna niets geeft een paniek** (zeker, geen aanvaller). `K/side.rs:105`. Voorstel: lege
  uitkomst en `None` onder 8000 Hz. Stand: Gefixt in `75eb8f51`, tests in het bestand zelf.
- **KV-30. Een foutmelding kan de inhoud van tekstberichten dragen** (zeker voor de tekst, vermoeden dat een app het logt, b).
  `K/sms.rs:450`. Voorstel: alleen de soort noemen. Stand: Open.
- **KV-31. De hartslag telt elk pakket als teken van leven** (zeker, geen aanvaller). `K/session.rs:448`. Voorstel: de vragende
  kant wacht op de `Pong`. Stand: Open, maar KV-3 sluit zo'n verbinding nu na 5 seconden.
- **KV-32. Kleine dingen** (klein, geen aanvaller tenzij anders gezegd). Stand: Open.
  - `K/pairing.rs:267`: twee koppelingen tegelijk kunnen een kring met net een tweede apparaat vervangen (vermoeden). Voorstel:
    opnieuw kijken onder het schrijfslot.
  - `K/engine.rs:420`: `rename_self` wijzigt `my_name` voor de verklaring er is; mislukt die, dan verschillen hello en kring tot
    de volgende start (zeker).
  - `K/net.rs:227`: de socket luistert op alle adressen, dus bij publiek IPv6 staat de poort (en KV-7, KV-11, KV-14) open voor
    internet (zeker, a). Voorstel: een regel in SECURITY.md.
  - `K/net.rs:232`: een tweede `tandemd run` op dezelfde datamap wordt niet geweigerd; twee engines met een identiteit (zeker).
    Voorstel: lockbestand.
  - `K/engine.rs:875`: `sign_message` tekent alle bytes; nu veilig, maar bytes die met `tandem-circle-statement-v1` beginnen
    zouden een verklaring tekenen.

### C-D. Kern: overdracht en data

Geen ernstige punten gevonden in dit deel.

**Middel:**

- **KD-1. Quick Share: een introductie mag miljoenen bestanden aankondigen en een ja opent ze allemaal** (zeker dat een grens
  ontbreekt, waarschijnlijk voor de crash, a en geen aanvaller). `K/quickshare/transfer.rs:244`. Alleen het frame van 8 MB
  begrenst; een vreemde laat zo de app vastlopen, en 300 foto's van een echte telefoon geven 300 open partbestanden tegen de
  zachte limiet van 256 van de Mac. Voorstel: hooguit 2000 bestanden en 100 teksten en een partbestand pas openen bij het eerste
  stuk. Stand: Gefixt in `c9a4eef1`, tests in `K/quickshare/`.
- **KD-2. Quick Share: onafgemaakte berichten stapelen zonder telling op, voor een ja** (zeker, a). `K/quickshare/link.rs:228`.
  Een buffer per lading-id (max 8 MB), aantal ids onbegrensd; na een ja zonder tijdslimiet tot de app sterft. Voorstel: weinig
  onafgemaakte ladingen tegelijk (4 voor de introductie). Stand: Gefixt in `c9a4eef1`, tests in `K/quickshare/`.
- **KD-3. Quick Share neemt voorgoed geen verbindingen meer aan na één mislukte accept** (zeker dat elke fout het beëindigt,
  waarschijnlijk dat een vreemde het kan, a en geen aanvaller). `K/quickshare/service.rs:254`. Een fout van `accept` (EMFILE, op
  macOS ECONNABORTED) beëindigt de luistertaak; het apparaat blijft zichtbaar maar weigert alles. Voorstel: `continue` met 100 ms
  slaap. Stand: Gefixt in `c9a4eef1`, tests in `K/quickshare/`.
- **KD-4. Quick Share: elke verbinding die faalt voor een introductie geeft een toast of melding** (zeker, a).
  `K/quickshare/service.rs:361`. Verbinden en sluiten of vier bytes rommel geeft honderden meldingen per seconde; de redentekst
  bevat 48 bytes naar keuze van de vreemde. Voorstel: alleen melden na een voltooide sleuteluitwisseling. Stand: Gefixt in
  `c9a4eef1`, tests in `K/quickshare/`.
- **KD-5. Quick Share: na het ja heeft niets een tijdslimiet en is niets te stoppen** (zeker, geen aanvaller en a na een ja).
  `K/quickshare/transfer.rs:297`. Telefoon buiten bereik zonder FIN: de kaart blijft op 40 procent met partbestanden en een van de
  acht plekken bezet; `stop()` laat lopende overdrachten leven. Voorstel: 30 s timeout om `link.next()` en elke lees in `send`, en
  `cancel(id)`. Stand: Deels gefixt in `c9a4eef1`: een halve minuut stilte beeindigt een lopende overdracht en ruimt op, het
  antwoord van de ander krijgt tweeenhalve minuut. Een overdracht afbreken vanuit de app en `stop()` die lopende overdrachten
  beeindigt zijn open (vraagt een nieuwe aanroep voor de apps).
- **KD-6. Gezondheid: elk apparaat in de kring kan de nachten van de telefoon wegduwen en de opslag vullen** (zeker, b).
  `K/session.rs:777`. `HealthRecords` wordt van iedereen aangenomen zonder grenzen: 2200 records met `start_ms` in de toekomst
  duwen alle echte nachten weg (ook die van het horloge, dat ze al losliet). Voorstel: alleen van een telefoon-lid, grenzen op
  aantal en lijsten, `start_ms` hooguit nu plus een dag. Stand: Gefixt in `e3e90d63`, tests in `K/health.rs` en `tests/health.rs`.
- **KD-7. Een eenmaal verstuurd bestand is steeds opnieuw op te halen en levert wat er nu op dat pad staat** (zeker, b).
  `K/transfer.rs:1262`. Elke pull zet het bestand terug op `Running` en vernieuwt `updated_ms`: een lid dat elke paar uur ophaalt
  houdt het aanbod open en krijgt weken later de huidige inhoud. Voorstel: `serve_file` weigert met `CHANGED_SINCE_SENT` als
  grootte of `source_modified_ms` afwijkt. Stand: Open.
- **KD-8. Bestanden: "verborgen" kijkt alleen naar namen met een punt, op Windows alleen naar het laatste padstuk** (zeker voor de
  code, Windows niet gedraaid, b). `K/files.rs:512`. Onder een verborgen map (`AppData`) wordt alles geserveerd, `.ssh` heeft een
  korte naam, een link naar een verborgen map wordt gevolgd en macOS kijkt niet naar de vlag. Bij een gedeelde profielmap kan een
  apparaat dat liegt de identiteitssleutel van de pc lezen (niet de standaard: een computer biedt niets aan tot de persoon mappen
  kiest). Voorstel: in `resolve` na `canonicalize` alle delen nalopen en de datamap nooit serveren. Stand: Open.
- **KD-9. Eén paniek in de gebeurtenisafhandeling van een app beëindigt alle gebeurtenissen tot herstart** (zeker voor de
  Rust-sink, waarschijnlijk voor Kotlin, geen aanvaller; b kan het mikken). `K/ffi.rs:2009`. De taak die gebeurtenissen aflevert
  roept de sink onbewaakt aan (anders dan `live::guarded`); de engine draait door maar de app is doof (zie AN-3). Voorstel:
  `catch_unwind` en loggen. Stand: Deels gefixt in `4bdf3b16`: Android vangt een fout in een gebeurtenis nu af. De pomptaak in de
  kern en de andere apps zijn open.
- **KD-10. Wat een aanbod over groottes zegt bindt niemand** (zeker, b). `K/transfer.rs:429`. Een lid biedt "note.txt, 1 kB" aan
  (`auto_accept` staat aan) en antwoordt de pull met grootte 2^62 en een eindeloze stroom: de telefoon schrijft tot de opslag vol
  is, ook op mobiele data. Voorstel: in `pull_item` eindigen met `changed` als `response.size != item.size`, `checked_add`. Stand:
  Open.
- **KD-11. Een map wordt overgedragen terwijl de engine stopt, en een overdracht waar het journaal niets van hoorde wordt nooit
  hersteld** (zeker, geen aanvaller). `K/transfer.rs:899`. `shutdown` annuleert, waardoor `receive_all` mappen naar Downloads gaat
  verplaatsen; het verplaatsen komt voor het journaal, dus een stop ertussen laat een dode plek achter en nooit een `Finished`.
  Bij afsluiten midden in een kopie naar een andere schijf staat er een halve map onder de echte naam (waarschijnlijk). De test
  `a_folder_handed_over_at_the_start_is_not_handed_over_again` faalt hierdoor onder belasting. Voorstel: in `hand_over_folders`
  terugkeren bij `cancel` en `shutdown` een lopende overdracht laten afmaken. Stand: Gefixt in `3a722b44`, tests in
  `tests/folders.rs`.

**Klein:**

- **KD-12. Bestanden buiten `Store::write` krijgen standaardrechten, de WebDAV-kopie staat in /tmp** (zeker voor de code, c).
  `K/webdav.rs:241`. Voorstel: 0700 op de datamap, de kopie in `<data>/webdav/` met 0600. Stand: Open.
- **KD-13. WebDAV: kleine dingen rond de loopback-server** (zeker voor 1 en 2, vermoeden voor 3, c). `K/webdav.rs:79`. Een falende
  `accept` laat de lus op volle snelheid draaien, elk lokaal proces kan zonder wachtwoord verbindingen openhouden en het
  wachtwoord wordt met `==` vergeleken. Voorstel: 100 ms slaap, 32 verbindingen, constante-tijdvergelijking. Stand: Open.
- **KD-14. De activiteitenlijst van Bestanden wordt weggespoeld door lezen** (zeker, b en gewoon gebruik). `K/files.rs:602`.
  Voorstel: een geslaagde lees niet noteren. Stand: Open.
- **KD-15. Bestanden, de kijkende kant: de host bepaalt wanneer het eindigt** (zeker, b). `K/files.rs:916`. Voorstel: `list`
  stoppen op 200.000 items, 30 s timeout in `ask`. Stand: Open.
- **KD-16. Bestanden: "niet overschrijven" wordt aan het begin van een upload gecontroleerd, niet aan het eind** (zeker, geen
  aanvaller). `K/files.rs:727`. Voorstel: de naam bij de start claimen met `create_new`. Stand: Open.
- **KD-17. Partbestanden die blijven staan** (zeker, geen aanvaller; b kan het opzettelijk). `K/transfer.rs:1028`. Voorstel:
  `temp` weghalen in de faaltakken. Stand: Open.
- **KD-18. Journaal: een mislukte schrijf wordt nooit herhaald, en het boekslot ligt over een fsync** (zeker voor 1 en 2,
  vermoeden voor 3, geen aanvaller). `K/journal.rs:435`. Op een volle schijf wordt `dirty` toch gewist, en een beschadigd record
  met te veel voortgangsregels geeft een paniek en een vergiftigd slot. Voorstel: `dirty` laten staan bij falen, zo'n record bij
  `load` opzij zetten. Stand: Open.
- **KD-19. Een lid kan dit apparaat onbegrensd werk geven met lijsten en aanbiedingen** (zeker, b). `K/transfer.rs:412`. Voorstel:
  64 wachtende aanbiedingen per afzender, `ask.items` ontdubbelen. Stand: Open.
- **KD-20. Quick Share: namen van een vreemde worden niet schoongemaakt** (zeker voor wat niet schoon is, vermoeden voor Windows,
  a na een ja). `K/quickshare/transfer.rs:164`. Besturingstekens en richtingstekens blijven; op Windows geven `a.txt:b`, `NUL` en
  `con.txt` problemen, namen boven zo'n 230 bytes falen op de partnaam. Voorstel: `folders::safe_part` in `candidates`. Stand:
  Gefixt in `c9a4eef1`, tests in `K/quickshare/`.
- **KD-21. Quick Share: een adres kan alle acht plekken nemen, twee kaarten groeien alleen** (zeker, a).
  `K/quickshare/service.rs:251`. Voorstel: twee verbindingen per bronadres en de kaarten begrenzen. Stand: Gefixt in `c9a4eef1`,
  tests in `K/quickshare/`.
- **KD-22. Camera naar OBS: ongeversleutelde video naar een vaste poort op loopback** (zeker, c, alleen als de persoon het
  aanzet). `K/live/tsout.rs:46`. Wie poort 47993 eerst bindt krijgt het camerabeeld; `wrapping_sub(first) * 9` paniekt in debug.
  Voorstel: in de instelling zeggen, of een unix-socket; `wrapping_mul`. Stand: Open.
- **KD-23. Live: een vormwijziging van de host gaat ongecontroleerd naar de app van de kijker** (zeker dat het niet gecontroleerd
  wordt, vermoeden voor de apps, b). `K/live/mod.rs:914`. Breedte, hoogte en framerate in `MediaUpdate` worden anders dan in
  `MediaAccept` niet gecontroleerd: nul of vier miljard. Voorstel: een `format` buiten 1 tot 16384 en 1 tot 240 laten vallen.
  Stand: Open.
- **KD-24. Live: berichten kunnen van plaats wisselen als de controlewachtrij vol is** (waarschijnlijk, geen aanvaller).
  `K/live/mod.rs:639`. Voorstel: een wachtrij per peer met een taak die in volgorde doorstuurt. Stand: Open.
- **KD-25. Namen van ontvangen bestanden staan in het systeemlog, een pad van de afzender gaat naar de ontvanger** (zeker, c en
  b). `K/transfer.rs:968`. Op `info`-niveau staat elke bestandsnaam in logcat of het unified log; een weigering stuurt de
  platformfout mee, op Android met het adres van de bron. Voorstel: de index loggen, `CANNOT_OPEN` zonder tekst. Stand: Open.
- **KD-26. Gezondheid: een telefoon in de kring kan een keuze voor altijd vastpinnen** (zeker, b). `K/health.rs:150`. Voorstel:
  een `at_ms` later dan nu plus een dag weigeren. Stand: Open.
- **KD-27. Kleine rekensommen op getallen van andere apparaten** (zeker, a voor de eerste en b voor de rest).
  `K/quickshare/service.rs:383`. Voorstel: `saturating_add` en `saturating_mul` (ook `K/health_insights.rs:197`). Stand: Deels
  gefixt in `c9a4eef1` (de sommen in Quick Share). `K/health_insights.rs` en `K/files.rs` zijn open.

### C-A. Android

**Ernstig:**

- **W-1. Horloge koppelen: een bevestiging is niet gebonden aan de sleutel waarvoor ze gegeven werd, zodat een man in het midden
  beide sleutels krijgt** (zeker, a en d; de aanval zelf niet gedraaid). `P/protocol/LinkEngine.kt:228`. De vlaggen voor
  bevestigen worden bij een tweede sleuteluitwisseling niet gewist; wie tijdens het koppelen binnen Bluetooth-bereik staat leest
  zo alle gespiegelde meldingen, beantwoordt berichten en gesprekken en typt (met W-5) op elke computer. Voorstel: een
  sleuteluitwisseling per koppelpoging, `confirmPairing(code)`. Stand: Gefixt in `3effb7ff`, tests in `P/protocol/LinkEngineTest`.
- **AN-1 (L-2). Een apparaat in de kring zet de gedeelde muis op de telefoon op afstand aan en klikt en typt dan zonder gedeeld
  scherm** (zeker, b). `A/engine/FeatureReport.kt:129`. `OpenSettings { page: "switch:pointer" }` zet de schakelaar aan (ook
  `switch:notifications`, `switch:focus`); daarna zijn alleen de permissie Bediening (standaard aan), de toegankelijkheidsdienst
  en een brandend scherm nodig. Voorstel: `turnOn` opent alleen de pagina, en `PointerIn.enter` weigert besturing Nooit. Stand:
  Deels gefixt in `db60d2fc`: een schakelaar op afstand omzetten vraagt nu de permissie Bediening (staat standaard aan). Dat de
  gedeelde muis een apparaat met 'Klikken en typen: Nooit' weigert is open.
- **AN-2 (L-1). Een apparaat in de kring zet de microfoon van de telefoon aan zonder vraag** (zeker, b).
  `A/audio/PhoneMicrophone.kt:44`. `MicRequest` komt de kern zonder poort door; met Tandem open en de opnamepermissie eerder
  gegeven start de dienst meteen, alleen het groene puntje verraadt het. Voorstel: altijd een vraag die het apparaat noemt, en een
  permissie voor `MicRequest`. Stand: Deels gefixt in `db60d2fc`: de microfoon aanzetten vraagt nu de permissie Bediening. Altijd
  vragen per apparaat is voor Mark (een vraag bij elke keer).
- **AN-3 (M-1). Eén uitzondering in de gebeurtenisafhandeling maakt de telefoon doof tot Tandem herstart** (zeker voor de keten, b
  of geen aanvaller). `A/engine/EngineHost.kt:371`. UniFFI maakt van een Kotlin-uitzondering een Rust-paniek en de pomptaak is
  weg: apparaten blijven "verbonden" maar niets komt meer aan. Een grote kopie op de Mac kan het doen (`setPrimaryClip` gooit
  boven de bindergrens, zo'n half miljoen tekens, niet geprobeerd). Voorstel: `runCatching` in `Sink.onEvent`, tekst knippen (zie
  KD-9). Stand: Gefixt in `4bdf3b16`, tests in `android/app/src/test/`.

**Middel:**

- **AN-4 (L-3). "Wil je scherm zien": het ja geeft ook klikken en typen, en de vraag zegt dat niet** (zeker, b).
  `A/live/LiveShareActivity.kt:53`. Met "Klikken en typen: vraag mij" (standaard) beslist de vraag op de telefoon, en die praat
  alleen over kijken; `controlWanted` wordt bewaard en nooit getoond. Voorstel: twee knoppen ("Toestaan, en laat klikken en typen"
  en "Alleen kijken"). Stand: Bewust niet gebouwd, voor Mark: twee knoppen in de vraag is een nieuw ontwerp, eerst laten zien.
- **AN-5 (L-4). Een apparaat in de kring laat de telefoon alles bellen, ook codes die de lijn veranderen, zonder vraag** (zeker,
  netwerkcodes waarschijnlijk, b). `A/calls/CallMonitor.kt:221`. `dial` geeft elk nummer ongezien aan `placeCall` en kijkt niet
  naar de schakelaar voor bellen: `**21*...#` zet doorschakelen aan. `handle()` neemt ook op en hangt op terwijl bellen uit staat.
  Voorstel: `dial` alleen met `prefs.callMirror` aan en een nummer zonder `*` of `#`; `handle` alleen bij `event.id == callId`.
  Stand: Deels gefixt in `4bdf3b16`: een nummer met `*` of `#` van een ander apparaat wordt niet gebeld. Vragen op de telefoon als
  hij vergrendeld is, is voor Mark.
- **AN-6 (W-2). Eén ongeauthenticeerde byte laat het horloge stoppen met zoeken en "opnieuw koppelen" zeggen; vreemden kunnen de
  telefoon een uur laten rusten** (zeker, deels waarschijnlijk, a). `H/link/WatchLink.kt:575`. Het horloge verbindt met wie het
  eerst adverteert; `NOT_PAIRED` of een verzegeld pakket beëindigt het zoeken voorgoed. Op de telefoon tellen mislukte sessies van
  wie dan ook (zes geven een uur rust). Geen sleutel nodig; opent W-1. Voorstel: een peer die faalt voor hij de sleutel bewees is
  "niet mijn telefoon". Stand: Bewust niet gebouwd, voor Mark: alleen op een echt horloge te zien.
- **AN-7 (L-6). Een apparaat in de kring opent op de telefoon uit zichzelf de schermkijker op volledig scherm, met een eigen
  beeld** (zeker, b). `A/engine/TandemService.kt:261`. Een `MediaOffer` opent de kijker meteen als Tandem voorop staat, en vanuit
  de achtergrond met de toestemming om over andere apps te tekenen; invoer gaat naar dat apparaat. Het maakt Tandem ook "voorop",
  wat AN-2 nodig heeft. Voorstel: een melding om aan te tikken, of een kleine vraag. Stand: Open.
- **AN-8 (L-7). Een hoesplaatje van een apparaat in de kring kan het geheugen van de telefoon vullen** (waarschijnlijk, b).
  `A/media/MediaMirror.kt:342`. De kern begrenst alleen de bytes (512 KB); de app decodeert op volle grootte zonder catch en
  bewaart er 24; een PNG van 20000 bij 20000 past erin. Voorstel: eerst de afmetingen lezen, boven 2048 weigeren of
  `inSampleSize`. Stand: Gefixt in `4bdf3b16`, tests in `android/app/src/test/`.
- **AN-9 (W-4). Import uit Health Connect leest alleen de eerste 1000 records van elke soort** (zeker, geen aanvaller).
  `A/watch/HealthConnectImport.kt:174`. `nextPageToken` wordt nooit gebruikt; een jaar stappen is veel meer en niets meldt dat de
  rest ontbreekt. De schrijfschakelaar gaat ook aan bij een van de drie permissies, waarna alles geweigerd wordt. Voorstel:
  pagina's doorlopen, per soort een `insertRecords`. Stand: Gefixt in `b81bee6b`, tests in `P/protocol/` en
  `android/app/src/test/`.
- **AN-10 (L-5). "Stil" op een gesprekskaart zet de beltoon voorgoed laag** (zeker, geen aanvaller). `A/calls/CallMonitor.kt:215`.
  Voorstel: het oude volume terugzetten bij idle, of `silenceRinger()` zoals het horloge. Stand: Gefixt in `4bdf3b16`, tests in
  `android/app/src/test/`.
- **AN-11 (L-8). De koppelscanner laat de camera nooit los** (waarschijnlijk, geen aanvaller). `A/ui/screens/PairScreen.kt:540`.
  Voorstel: `provider.unbind(preview, analysis)` in `onDispose`. Stand: Gefixt in `4bdf3b16`, tests in `android/app/src/test/`.
- **W-3. Een lange titel in een mediasessie of een lange nudge van een kringapparaat laat Tandem crashen zolang een horloge
  verbonden is** (zeker voor de worp, niet op een toestel geprobeerd dat een sessie 64 KB tekst draagt; c en b).
  `P/protocol/LinkEngine.kt:125`. `LinkEngine.send` gooit boven 64 KB en `pump()` vangt niets; na de herstart vraagt het horloge
  alles opnieuw en het crasht weer. Voorstel: `send` geeft `false` in plaats van te gooien en wat naar de pols gaat wordt geknipt.
  Stand: Gefixt in `3effb7ff`, tests in `P/protocol/LinkEngineTest`.
- **W-5. De schakelaar "het horloge mag een computer besturen" is geen grens, en het horloge mag elke toets sturen** (zeker, d en
  b). `A/watch/WatchBridge.kt:851`. De telefoon bewaart wat het horloge zegt (`MouseEnabled`) en geeft elke toets met elke
  modifier door, terwijl de horloge-app alleen twee pijltjes stuurt; wie op de horlooglink spreekt typt zo (Spotlight, Terminal)
  op elke computer die invoer toestaat. Voorstel: het horloge mag de schakelaar uit maar niet aan zetten, alleen twee toetsen en
  klikken tot 3. Stand: Gefixt in `5935515f`, tests in `P/protocol/WatchInputRulesTest`. Deels: het horloge mag alleen nog de twee
  pijltjestoetsen sturen en hooguit een driedubbele klik. Dat het horloge en elk apparaat in de kring de schakelaar zelf aan mogen
  zetten is bewust zo (de schakelaar staat ook op het horloge), voor Mark.

**Klein:**

- **AN-12 (M-13). Wat een apparaat in de kring de telefoon zonder permissie kan laten doen** (zeker, b; aanvulling op R-B22).
  `K/trust.rs:153`. Naast AN-1, AN-2, AN-4, AN-7 en AN-14: `ShareText` zet tekst op het klembord ongeacht de schakelaar en opent
  een link meteen; `Wifi::Share` toont zonder dat de telefoon erom vroeg "netwerk opslaan" met wachtwoord naar keuze van de
  afzender. Voorstel: tekst alleen bij klembord aan, `shared()` eist `Join.Asking`. Stand: Bewust zo, voor Mark: welke berichten
  achter welke permissie horen is een keuze.
- **AN-13 (M-9). Acties op meldingen werken op elke melding van de telefoon** (zeker, b). `A/mirror/MirrorListener.kt:222`.
  Voorstel: alleen sleutels die naar dat apparaat gingen. Stand: Open.
- **AN-14 (M-12). Hotspot: "extra voor vandaag" wordt over Bluetooth geweigerd en is over het netwerk geen limiet** (zeker, b of
  geen aanvaller). `A/hotspot/HotspotProtocol.kt:146`. `decode` laat `ACTION_ON_EXTRA` niet door; over het netwerk telt `extra`
  elke keer 1024 MB bij en schakelt het wachten na handmatig uitzetten uit. Voorstel: `ACTION_ON_EXTRA` toevoegen, het extra een
  keer per dag geven. Stand: Open.
- **AN-15 (M-2). Een binnengekomen bestand opent als wat de afzender zegt, onder de naam van de afzender** (zeker voor de code,
  waarschijnlijk voor MediaStore, b). `A/engine/AndroidFiles.kt:55`. `IMG_2041.jpg` met een APK-type wordt `.apk` en de melding
  opent het installatieprogramma (een tik op de melding en op Installeren blijven nodig). Voorstel: het type uit de extensie
  halen. Stand: Open.
- **AN-16 (M-3). "Klembord sturen" stuurt ook een bestandsadres dat een andere app achterliet, met Tandems eigen rechten** (zeker,
  c). `A/engine/EngineHost.kt:716`. `readClipboard()` laat `file://` en eigen `content://`-adressen door; met een apparaat online
  stuurt de tegel zonder vraag. Voorstel: `allowed()` ook daar toepassen. Stand: Open.
- **AN-17 (M-8). Twee tegels werken op een vergrendelde telefoon** (zeker in de code, waarschijnlijk op de telefoon; wie de
  telefoon vasthoudt). `A/share/PointerTileService.kt:25`. Voorstel: `unlockAndRun` bij vergrendeld. Stand: Open.
- **AN-18 (M-7). Quick Share: aan en uit kort na elkaar kan het laten draaien terwijl de schakelaar uit zegt** (zeker voor de
  ontbrekende volgorde, geen aanvaller, helpt a). `A/quickshare/QuickShareHost.kt:119`. Voorstel: een `Mutex` om beide. Stand:
  Open.
- **AN-19 (M-14). Een debugbuild op een echte telefoon antwoordt elke app: tekstberichten, typen, Niet storen** (zeker, c, alleen
  debugbuild). `android/app/src/debug/AndroidManifest.xml:5`. Acht exported receivers zonder permissie; niet in een releasebuild.
  Voorstel: `android:permission="android.permission.DUMP"`. Stand: Open.
- **AN-20 (W-9). Een computer in de kring opent het muisscherm op het horloge terwijl de schakelaar uit staat, en noemt een
  Bluetooth-adres** (zeker, b). `A/watch/WatchBridge.kt:153`. `openMouse` kijkt niet naar `mouseOn`; het horloge opent over het
  vergrendelscherm, houdt het scherm aan en koppelt bij een genoemd `btAddress` zelf Bluetooth. Voorstel: `if (!mouseOn) return`.
  Stand: Bewust niet gebouwd, voor Mark: het verandert hoe de Mac het horloge als muis start.
- **AN-21 (L-12). De klaargehouden opname is niet gebonden aan het apparaat waarvoor hij bewaard werd** (zeker, b).
  `A/live/LiveShare.kt:126`. Voorstel: `peer` in `WarmCapture`. Stand: Open.
- **AN-22 (L-11). Een tweede verzoek terwijl de vraag in beeld staat krijgt geen vraag** (zeker, geen aanvaller).
  `android/app/src/main/AndroidManifest.xml:209`. Voorstel: `onNewIntent` overschrijven. Stand: Open.
- **AN-23 (W-7). De telefoon neemt elke Bluetooth LE-verbinding voor het horloge** (waarschijnlijk, geen aanvaller).
  `A/watch/PhoneBleServer.kt:248`. Oordopjes of een tracker stoppen het adverteren 15 s; terwijl het horloge verbonden is krijgt
  elk ander apparaat `cancelConnection`. Voorstel: pas het horloge noemen als het onze CCC-descriptor schrijft. Stand: Bewust niet
  gebouwd, voor Mark: alleen op een echt horloge te zien.
- **AN-24 (W-6). Een peer met de linksleutel kan de andere kant laten crashen: lijstlengtes, een lege update, een volle schijf**
  (zeker, d; de volle schijf heeft geen aanvaller nodig). `P/protocol/Messages.kt:571`. Lengtes van de draad (2^31-1) geven een
  geheugenfout; een `UpdateOffer` met grootte 0 hasht een bestand dat er niet is; `onPart` crasht steeds op een volle
  horlogeschijf. Voorstel: lengtes door `list()`, grootte 1 byte tot 64 MB. Stand: Gefixt in `3effb7ff` (de lengtes) en `b81bee6b`
  (de update op het horloge), tests in `P/protocol/` en `android/app/src/test/`.
- **AN-25 (L-20). De terminal logt in bij wat op poort 22 antwoordt op een adres waar de computer ooit gezien is** (vermoeden, a).
  `A/ui/components/TerminalCard.kt:38`. Voorstel: de hostsleutel per apparaat-id bewaren. Stand: Open.
- **AN-26 (L-25). Na één vingerafdruk ontgrendelt de kijker de computer steeds zelf** (zeker, iemand in de kamer; zo bedoeld, af
  te wegen). `A/screen/ScreenViewer.kt:117`. Voorstel: de goedkeuring na een minuut laten verlopen. Stand: Open.
- **AN-27 (L-21). Een map van een andere provider wordt een verzonnen pad** (zeker voor het pad, vermoeden voor `primary:../..`,
  c). `A/ui/screens/FileAccessScreen.kt:110`. `pathOfTree` neemt elk document-id als `volume:relatief`; een map uit Downloads of
  de cloud geeft een pad dat nooit werkt. Voorstel: `null` tenzij de authority `com.android.externalstorage.documents` is. Stand:
  Open.
- **AN-28 (M-10). Meldingen die een app geheim noemt worden toch doorgestuurd** (zeker, geen aanvaller, privacy).
  `A/mirror/MirrorListener.kt:33`. Voorstel: dat in `worthSending` weigeren. Stand: Open.
- **AN-29 (L-23). Wat op de telefoon speelt gaat naar logcat** (zeker, geen aanvaller, privacy). `A/media/MediaMirror.kt:200`.
  Voorstel: alleen bij `BuildConfig.DEBUG`. Stand: Open.
- **AN-30 (W-12). Gezondheidswaarden in het log, en ruwe nachten waar een kabel bij kan** (zeker, geen aanvaller, privacy).
  `H/track/HeartTracker.kt:203`. Voorstel: tellingen loggen, ruwe nachten in de privémap. Stand: Gefixt in `b81bee6b`, tests in
  `P/protocol/` en `android/app/src/test/`.
- **AN-31 (L-26). Kleine getallen van buiten zonder controle (verharding)** (vermoeden, b). `A/live/PointerTrack.kt:47`. `along`
  laat NaN door `coerceIn`, maten van `MediaUpdate` gaan zonder bereik naar `setFixedSize`, `onInput` leest `shares` terwijl de
  hoofddraad het wijzigt. Voorstel: `isFinite`, maten op 1 tot 16384, `CopyOnWriteArraySet`. Stand: Open.
- **AN-32 (M-4). Geen uitzonderingshandler op de scope van de app: een kale `launch` die gooit stopt Tandem** (zeker, geen
  aanvaller). `A/TandemApp.kt:19`. Voorstel: een `CoroutineExceptionHandler` in `Graph`. Stand: Open.
- **AN-33 (M-11). Meldingenluisteraar: een map door drie threads, en een melding van een andere app kan Tandem op Android 12
  stoppen** (zeker voor de threads, waarschijnlijk voor de crash, c of geen aanvaller). `A/mirror/MirrorListener.kt:39`. `active`
  is een `HashMap`; een eigen Parcelable in de extras laat de `launch` zonder catch een `BadParcelableException` gooien. Voorstel:
  `ConcurrentHashMap` en `runCatching`. Stand: Open.
- **AN-34 (L-9). Een vinger die omlaag is als het delen eindigt blijft omlaag** (zeker voor de code, waarschijnlijk voor het
  uiterlijk, geen aanvaller). `A/live/RemoteInput.kt:250`. Voorstel: `RemoteInput.release()` aanroepen. Stand: Open.
- **AN-35 (L-10). Typen vanaf een computer herschrijft het hele veld, wat wachtwoorden en lange teksten breekt** (waarschijnlijk,
  geen aanvaller). `A/live/TandemAccessibilityService.kt:154`. In een wachtwoordveld geeft Android bolletjes, en een veld boven
  100000 tekens wordt afgekapt teruggezet. Voorstel: op Android 13 en hoger `commitText` van de invoermethode van de dienst.
  Stand: Open.
- **AN-36 (L-13). Twee starts van geluid kort na elkaar laten een speakerthread en vergrendelingen achter** (waarschijnlijk, geen
  aanvaller). `A/audio/RemoteAudioPlayer.kt:95`. Voorstel: een `Mutex` om `start`. Stand: Open.
- **AN-37 (L-14). Geluid van een apparaat dat stil wordt zonder stop houdt de telefoon zes uur wakker** (zeker, geen aanvaller of
  b). `A/audio/RemoteAudioPlayer.kt:205`. Voorstel: na 30 s zonder pakket beëindigen. Stand: Open.
- **AN-38 (L-15). De media van de telefoon blijven gedempt als Tandem sterft tijdens het sturen van het geluid** (zeker, geen
  aanvaller). `A/live/SoundShareService.kt:166`. Voorstel: "gedempt door Tandem" in de voorkeuren en bij de start ontdempen.
  Stand: Open.
- **AN-39 (L-16). Encoder en decoder worden niet vrijgegeven als het opzetten mislukt** (zeker voor het lek, vermoeden voor de
  frequentie, geen aanvaller of b). `A/live/LiveEncoder.kt:37`. Voorstel: `release()` in de catch en `MIN_SIDE` naar zo'n 96.
  Stand: Open.
- **AN-40 (L-17). De camera die aan een Mac getoond wordt stopt zonder woord als een ander camerascherm opent** (waarschijnlijk,
  geen aanvaller). `A/live/CameraPipeline.kt:63`. Voorstel: `unbind` van de eigen use cases. Stand: Open.
- **AN-41 (L-18). Versturen vanaf de pagina van een apparaat stopt nog als de pagina verdwijnt (rest van R-B17)** (zeker, geen
  aanvaller). `A/ui/screens/DeviceDetailScreen.kt:86`. Voorstel: `context.graph.scope.launch`, zoals `DevicesScreen`. Stand: Open.
- **AN-42 (L-19). De terminal verliest zijn login bij een draai van de telefoon en laat een login open als je tijdens het
  verbinden weggaat** (zeker voor het eerste, waarschijnlijk voor het tweede, geen aanvaller).
  `A/ui/screens/TerminalScreen.kt:121`. Voorstel: de sessie per apparaat in de graph houden en `made` sluiten als de coroutine
  niet meer actief is. Stand: Open.
- **AN-43 (L-22). Acties op een gesprek zijn niet aan het gesprek gebonden, en de toestand veroudert** (zeker, geen aanvaller).
  `A/calls/CallMonitor.kt:92`. Voorstel: `id` vergelijken en de toestand voor de vroege return bewaren. Stand: Open.
- **AN-44 (L-24). Een paar knoppen crashen op een telefoon zonder het scherm dat ze openen** (zeker, geen aanvaller).
  `A/ui/screens/FileAccessScreen.kt:141`. Voorstel: een helper met `runCatching` en een toast. Stand: Open.
- **AN-45 (M-16). Quick Share: het eind van een verzending verwijdert de bestanden van alle verzendingen** (zeker, geen
  aanvaller). `A/quickshare/QuickShareHost.kt:316`. Voorstel: een map per verzending met id. Stand: Open.
- **AN-46 (M-5). Zoek mijn telefoon: de "volledig scherm"-actie van de melding is de Stop-knop** (vermoeden, geen aanvaller).
  `A/engine/FindPhone.kt:67`. Voorstel: `setFullScreenIntent` weghalen. Stand: Open.
- **AN-47 (M-6). `startForeground` van de dienst die Tandem levend houdt heeft geen catch** (vermoeden, geen aanvaller).
  `A/engine/TandemService.kt:62`. Voorstel: `try`/`catch` met `stopSelf()`. Stand: Open.
- **AN-48 (W-10). Start van de voorgronddienst op het horloge: de catch veroorzaakt een crash, en een herstart op de achtergrond
  wordt niet gevangen** (vermoeden, geen aanvaller). `H/link/LinkService.kt:60`. Voorstel: `Exception` vangen rond
  `startForeground`, `START_NOT_STICKY` bij een geweigerde start. Stand: Open.
- **AN-49 (W-11). Het horloge als Bluetooth-muis: beweging wordt op de ene thread opgeteld en op een andere afgenomen** (zeker
  voor de threads, klein effect, geen aanvaller). `H/link/HidMouse.kt:135`. Voorstel: `@Synchronized` op `move`, `scroll` en
  `flush`. Stand: Gefixt in `b81bee6b`, tests in `P/protocol/` en `android/app/src/test/`.
- **AN-50 (M-15). Niets draait lint, dus "NewApi is een fout" bewaakt niets** (zeker, geen aanvaller).
  `android/app/build.gradle.kts:101`. Voorstel: `lintDebug` in `ci.yml` met een baseline. Stand: Open.
- **AN-51 (M-17). Kleine dingen die toestand half laten** (vermoeden en zeker, per regel, geen aanvaller).
  `A/files/TandemDocumentsProvider.kt:61`. `graph` kan nog niet gezet zijn (vermoeden); `A/engine/AndroidVault.kt:44` schrijft de
  identiteit zonder sync (vermoeden); `A/engine/FindPhone.kt:58` laat het alarmvolume hoog na een eind tijdens rinkelen;
  `A/engine/EngineHost.kt:307` `stop()` tijdens `Starting` doet niets; namen en adressen in logcat (`:669`). Voorstel: per regel
  klein. Stand: Open.
- **W-8. Acties vanaf het horloge zijn niet gebonden aan wat op het horloge getoond werd** (zeker, d).
  `A/watch/WatchNotifications.kt:38`. `perform` zoekt de sleutel tussen alle actieve meldingen, ook van weggelaten apps;
  `calls.perform` negeert `message.id`, dus een late ophanging beëindigt het volgende gesprek. Voorstel: alleen sleutels die naar
  het horloge gingen, `CallAction.id` vergelijken. Stand: Gefixt in `5935515f`, tests in `P/protocol/WatchInputRulesTest`.

- **AN-52. Bluetooth-advertenties van een gestopte Tandem blijven op de Oppo uitzenden** (gemeten door de Oppo-sessie op
  2026-12-08, 0.3.58 op ColorOS 16; oorzaak in de stack zeker, waar ze vandaan komen waarschijnlijk, geen aanvaller maar wel
  privacy en accu). Er stonden 8 advertenties aan: 7 van processen die al dood zijn (sinds 11-18), elk verbindbaar, om de
  250 ms, TX −7 dBm, en 1 van het levende proces om de 1 s. 250 ms is `ADVERTISE_MODE_BALANCED`, en dat gebruikt alleen
  `A/watch/PhoneBleServer.kt:165` (op main `21244f1`) (de horlogelink) in de eerste minuut na de start of na het weggaan van het horloge; daarna
  zet `slowDown` (`:149`, `SLOW_DOWN_MS` 60 s) hem op 1 s. De hotspot (`A/hotspot/BleHotspotServer.kt:189`) zendt altijd om de 1 s en
  Quick Share (`A/quickshare/QuickShareWake.kt:51`) is niet verbindbaar en stopt vanzelf. Dus: elke keer dat Tandem binnen een
  minuut na de start stopt (een update die zichzelf installeert, een crash, het systeem dat hem afschiet), blijft die snelle
  advertentie staan. Gewoon Android ruimt die op als het proces sterft; ColorOS doet dat kennelijk niet, en de app kan ze daarna
  niet meer stoppen (de callback is weg). De twee GATT-servers (app_if 215 en 216) zijn wel gewoon: hotspot en horlogelink in
  hetzelfde proces, en een verbonden apparaat staat onder elke server, dus XX:25:1A is één apparaat (waarschijnlijk het horloge).
  Voorstel (keuze voor Mark, niets gebouwd): (a) voor het installeren van een update en in `onDestroy` van de dienst eerst
  `stop()` van beide servers; (b) de horlogelink niet snel laten beginnen maar pas na een paar seconden, of meteen om de 1 s;
  (c) `startAdvertisingSet` met een vaste set die bij een nieuwe start eerst opgeruimd wordt. Wat er nu staat gaat weg met
  Bluetooth uit en aan (test van Mark loopt). Stand: Open, wacht op Mark.
- **AN-53. Het inlogscherm van Terminal mooier** (wens van Mark, 2026-12-08). Nu: een kop met het apparaat, drie losse rijen (naam,
  wachtwoord, poort) met elk een rondje, een brede knop Log in en een tweede knop voor een sleutel van de telefoon, en daaronder een
  lege halve pagina. Eerst twee of drie varianten als screenshot in licht en donker laten kiezen (`TerminalScreen.kt`). Stand: Open.

### C-H. Horloge: accu

Uit de code gelezen, niets gemeten; geen aanvaller en geen ernst, alleen verwachte kosten, in die volgorde. Het energielogboek van
het horloge (`power/power-<dag>.jsonl`) kan de eerste drie bevestigen.

- **AW-1. De telefoon duwt batterijen, spelers en hoesjes naar een horloge waar niemand naar kijkt** (zeker dat het zo verstuurd
  wordt, kosten een gok). `A/watch/WatchBridge.kt:235`. Elke procent, track en sprong van meer dan 3 s en elke hoes (tot 6 KB)
  wekt radio en processor, ook met donker scherm. Voorstel: het horloge meldt scherm aan en uit; uit houdt de telefoon alleen het
  nieuwste vast. Stand: Gefixt in `56a3936e` (tests in `P/protocol/SendGateTest` en `LiveHeartLimitTest`): het horloge zegt
  wanneer zijn scherm aan en uit gaat, en de telefoon houdt batterijen, spelers, hoezen, doelen en stille meldingen vast tot het
  scherm aan gaat. Niet gemeten op een horloge.
- **AW-2. Zoeken naar een telefoon die er niet is: de scan houdt zijn stand zolang het horloge slaapt** (zeker voor de timers,
  waarschijnlijk dat het horloge erdoorheen slaapt). `H/link/WatchBleClient.kt:179`. Een stint eindigt met `handler.postDelayed`,
  een uptime-timer die stilstaat in de slaap, terwijl een gefilterde scan in de chip doorloopt. Voorstel: eindigen met
  `AlarmManager.set(ELAPSED_REALTIME_WAKEUP, ...)`. Stand: Gefixt in `fefcb05c`, tests in `P/protocol/LinkPriorityTest` en
  `ScanPolicyTest`: de snelle en de vlotte zoekstand eindigen nu op de klok; het rusten tussen twee keer zoeken wacht nog op een
  wakker horloge, dat kost weinig.
- **AW-3. Meldingen: elke app tenzij weggelaten, ook stille, en na elke herverbinding opnieuw twintig** (zeker voor wat verstuurd
  wordt). `A/watch/WatchBridge.kt:573`. Elke melding is een wake-up en de icoontjes (tot 6 KB) gaan per verbinding opnieuw.
  Voorstel: stille meldingen vasthouden zolang het horlogescherm uit is, bij herverbinden alleen sturen wat het horloge niet
  toont. Stand: Gefixt in `56a3936e` (tests in `P/protocol/SendGateTest` en `LiveHeartLimitTest`): het horloge zegt wanneer zijn
  scherm aan en uit gaat, en de telefoon houdt batterijen, spelers, hoezen, doelen en stille meldingen vast tot het scherm aan
  gaat. Niet gemeten op een horloge.
- **AW-4. Hartslag de hele dag: een eigen meting die minuten kan blijven aanstaan** (zeker voor de periodes, welk geval Marks
  horloge is een gok). `H/track/PassiveHealth.kt:66`. Zonder waarde of zonder wake-up-sensor stopt `postDelayed(giveUp, 120 s)`
  pas bij de volgende beweging: tot 4 minuten licht per slot van 5. Voorstel: geen eigen meting zonder wake-up-sensor, stoppen op
  `elapsedRealtime`. Stand: Bewust niet gebouwd, voor Mark: raakt de hartmeting, eerst meten op het horloge.
- **AW-5. Polsbeweging de hele dag: elke 4 minuten een wake-up zolang het horloge om is** (zeker voor de periodes).
  `H/track/AutoSleep.kt:37`. Voorstel: buiten het nachtvenster batches van 10 tot 15 minuten. Stand: Bewust niet gebouwd, voor
  Mark: raakt de slaapmeting, eerst meten op het horloge.
- **AW-6. Een nacht opnemen: de hartslagsensor de hele nacht, elke 5 minuten een wake-up** (zeker voor de periodes, kosten een
  gok). `H/track/TrackingService.kt:104`. 12 wake-ups per uur, zo'n 5 MB per nacht; de bedtijdmodus start de sensor voor iemand
  slaapt. Voorstel: de passieve feed van het systeem gebruiken of 30 s per 2 minuten. Stand: Bewust niet gebouwd, voor Mark: raakt
  de slaap- en hartmeting, eerst meten op het horloge.
- **AW-7. De hartslag "nu": elke 2 s een wake-up en bericht, en elke 30 s een vraag terwijl het horloge rust** (zeker voor de
  periodes). `H/track/LiveHeart.kt:26`. Een open horlogekaart op een tweede scherm geeft 8 uur per dag hiervan; in de 30 minuten
  rust vraagt de telefoon toch door (120 wake-ups per uur). Voorstel: de telefoon stopt met vragen als het horloge zelf stopt
  (`HeartNow(0)`). Stand: Gefixt in `56a3936e` (tests in `P/protocol/SendGateTest` en `LiveHeartLimitTest`): het horloge zegt
  wanneer zijn scherm aan en uit gaat, en de telefoon houdt batterijen, spelers, hoezen, doelen en stille meldingen vast tot het
  scherm aan gaat. Niet gemeten op een horloge.
- **AW-8. De link blijft veel langer op de snellere stand dan de bedoelde 15 seconden** (zeker voor de regel, waarschijnlijk voor
  het effect). `H/link/WatchBleClient.kt:144`. Terug naar laag vermogen loopt via een uptime-timer; drie drops in een uur zetten
  rusten een halve dag uit. Voorstel: bij scherm uit meteen laag vermogen, kijken op `elapsedRealtime`, het verbod een uur. Stand:
  Gefixt in `fefcb05c`, tests in `P/protocol/LinkPriorityTest` en `ScanPolicyTest`.
- **AW-9. Elke herverbinding is een scan, 30 seconden op de snelle stand en alles opnieuw sturen** (zeker voor wat verstuurd
  wordt). `H/link/WatchBleClient.kt:241`. 25 tot 45 KB per keer; aan de rand van het bereik elke halve minuut. Voorstel: het
  horloge zegt in `SyncRequest` wat het nog heeft. Stand: Bewust niet gebouwd, voor Mark: verandert hoe horloge en telefoon
  opnieuw synchroniseren, eerst meten op het horloge.
- **AW-10. Elke release van de telefoon-app stuurt de hele horloge-app over Bluetooth** (zeker per versie, de minuten zijn een
  gok). `A/watch/WatchUpdater.kt:71`. Voorstel: alleen aanbieden als het horloge laadt of meer dan half vol is. Stand: Gefixt in
  `b81bee6b`.
- **AW-11. Het muisscherm: scherm zonder einde aan, drie sensoren 200 keer per seconde, de snelste link** (zeker).
  `H/ui/PointerActivity.kt:212`. Niets sluit het scherm en gyroscoop en versnellingsmeter staan altijd aan, ook al dienen ze
  alleen voor knijpen (zie AN-20). Voorstel: die twee alleen bij knijpen registreren, sluiten na 2 minuten zonder beweging. Stand:
  Bewust niet gebouwd, voor Mark: verandert hoe het muisscherm van het horloge werkt, eerst meten op het horloge.
- **AW-12. Wat het horloge zelf stuurt** (zeker voor de periodes, klein naast AW-1). `H/link/LinkService.kt:29`. Voorstel:
  batterij in stappen van 5 procent bij scherm uit. Stand: Open.
- **AW-13. Stappen: een levering van het systeem per stuk lopen, een schrijf per totaal** (zeker voor de code).
  `H/track/PassiveHealth.kt:85`. Voorstel: een keer opslaan per levering. Stand: Gefixt in `b81bee6b`.
- **AW-14. Trillen, bellen en schermen die oplichten** (zeker, alles is de functie). `H/notify/CallAlerts.kt:57`. Voorstel: het
  trillen na 60 s stoppen, wat de telefoon ook zegt. Stand: Gefixt in `b81bee6b`.
- **AW-15. Gezocht en niet gevonden, of te klein om te tellen.** Op het horloge zelf: geen wake locks, WorkManager, tegels,
  complicaties, microfoon of eigen netwerk; twee voorgronddiensten die de processor niet wakker houden; twee tot vier alarmen per
  dag. Stand: Geen punt, alleen vastgelegd.

### C-M. Mac

Niet gelezen: de rest van `M/Platform/Screen/` (vergrendeld scherm, opname, encoder, virtueel scherm), het geluid
(`SpeakerCapture`, `SystemAudioTap`, `PhoneMicrophone`), `Hotspot.swift` (alleen doorzocht), `MessagesStore.swift` (sms), het
meeste van `M/Live/`, `EngineModel.swift` buiten het middenstuk (regel 1 tot 440, 1470 tot 1612 en na 1700),
`FileProviderExtension.swift` na regel 140 en `macos/UI/` (alleen doorzocht).

Geen ernstige punten gevonden in dit deel.

**Middel:**

- **MC-1. Quick Share: bestanden van een vreemde krijgen geen quarantainemerk, en "Open link" opent elk soort adres** (zeker, a).
  `M/Platform/QuickShare.swift:171`, `:31`, `M/UI/QuickShareCard.swift:159`. `accept` laat de kern direct in de downloadmap
  schrijven, dus `Quarantine.mark` wordt nooit gebruikt en een dubbelklik op een `.command` start zonder Gatekeeper-vraag. Een
  tekst die de afzender "url" noemt wordt de knop "Open link" en opent elk schema (`file:`, `smb:`, `vnc:`, `ssh:`). Voorstel:
  merken in `received(paths:)` (ook mappen), de link alleen voor http en https, een waarschuwing bij namen die iets uitvoeren
  (`FilesBrowser.runsSomething`). Stand: Gefixt in `d0a4fa1d`, tests in `macos/Tests/TandemLogicTests` waar het kon; het merk zelf
  en de rest alleen op een echte Mac te zien.
- **MC-2. Bestanden via slepen, klembord of als map krijgen geen quarantainemerk** (zeker, b). `M/Platform/DragLanding.swift:73`,
  `DragCarrier.swift:196`, `ClipboardFiles.swift:106`, `Files.swift:25`. Een apparaat dat zijn aanwijzer deelt, of met klembord
  aan (standaard), zet een bestand met eigen naam in Finder, op het bureaublad of op het plakbord zonder `com.apple.quarantine`.
  Bij een map staat het merk alleen op de map, niet op wat erin zit. Voorstel: merken in `place`, `pressed` en `finished`, en
  `Quarantine.mark` recursief maken. Stand: Gefixt in `d0a4fa1d`, tests in `macos/Tests/TandemLogicTests` waar het kon; het merk
  zelf en de rest alleen op een echte Mac te zien.
- **MC-3. De `TANDEM_DEBUG_*`-haken zitten in de releaseapp, en een ervan schrijft het toegangsbeleid voor altijd om** (zeker, c).
  `M/App/DebugSupport.swift:56`, `:74`, `M/Platform/ScreenshotSender.swift:~108`, `M/Platform/Screen/ScreenHost.swift:1107`,
  `M/Platform/AppIdentity.swift:23`, `M/App/TandemApp.swift:90`. Alleen `TANDEM_DEBUG_DIR` moet gezet zijn. Een proces van
  dezelfde gebruiker start de ondertekende app (met Schermopname en Toegankelijkheid) met `TANDEM_DEBUG_SCREEN=always`: elk
  apparaat in de kring mag dan zonder vraag kijken en bedienen, ook als de variabele weg is, want het beleid is bewaard. Voorstel:
  alles in `#if DEBUG` of alleen op een ontwikkelbuild, en een haak schrijft nooit beleid. Stand: Gefixt in `d0a4fa1d`, tests in
  `macos/Tests/TandemLogicTests` waar het kon; het merk zelf en de rest alleen op een echte Mac te zien.
- **MC-4. Elk apparaat in de kring kan op deze Mac typen, zonder sessie en zonder vraag** (zeker, b; zelfde familie als R-B22).
  `M/Model/EngineModel.swift:~757`, `M/Platform/InputInjector.swift:67`. Alleen de kernpermissie Bediening (standaard aan) en
  `mediaPolicy.control != .never` tellen. Een gestolen apparaat stuurt Cmd+Spatie en dan `.text` met een opdracht voor Terminal.
  Voorstel: bij de eerste invoer van een apparaat dezelfde vraag als voor het scherm, en toetsen met Cmd of Ctrl negeren zonder
  recente aanwijzerbeweging van dezelfde bron. Stand: Bewust niet gebouwd, voor Mark: vraagt een nieuwe vraag of een nieuwe
  permissie.
- **MC-5. Elk apparaat in de kring opent webpagina's op de Mac zonder vraag** (zeker, b; ontvangende kant van R-B1).
  `M/Model/EngineModel.swift:640`. `ShareText` met `open: true` opent meteen de standaardbrowser (alleen http en https);
  `Msg::ShareText` heeft geen regel in `trust::needed_for` en de melding komt achteraf. Voorstel: een nieuwe permissie `OpenLinks`
  (standaard uit voor computers), anders op het klembord en een melding met een knop Openen. Stand: Bewust niet gebouwd, voor
  Mark: vraagt een nieuwe vraag of een nieuwe permissie.
- **MC-6. Het geluidsstuurprogramma wordt als root gekopieerd uit een map die de gebruiker kan schrijven** (vermoeden, c).
  `M/Platform/TandemAudioDriver.swift:~80`. `install` kopieert `TandemAudio.driver` uit de appbundle met beheerdersrechten naar
  `/Library/Audio/Plug-Ins/HAL`. Een proces van dezelfde gebruiker vervangt de binary kort ervoor en `coreaudiod` laadt hem; of
  bibliotheekvalidatie dat tegenhoudt is niet nagegaan. Voorstel: als root eerst `codesign --verify --strict` en het team-id
  controleren (zoals `Updater.signedByOurDeveloperID`), en kopieren vanuit een tussenkopie van root. Stand: Gefixt in `d0a4fa1d`,
  tests in `macos/Tests/TandemLogicTests` waar het kon; het merk zelf en de rest alleen op een echte Mac te zien.
- **MC-7. KeepAwake: snel aan en uit kan het slapen van het hele systeem voorgoed uitzetten** (waarschijnlijk, b of geen
  aanvaller). `M/Platform/KeepAwake.swift:127`, `:178`. `applyLid` vergelijkt met `disabledKey`, dat pas na afloop van de losse
  `sudo pmset` geschreven wordt. Aan en dan uit tijdens die opdracht laat `pmset -a disablesleep 1` staan en de Mac slaapt nooit
  meer, ook niet in een tas. `Msg::KeepAwake` heeft geen permissie. Voorstel: een seriele werker die na elke run `on && lidClosed`
  opnieuw leest, en altijd herstellen bij `shutdown`. Stand: Gefixt in `d0a4fa1d`, tests in `macos/Tests/TandemLogicTests` waar
  het kon; het merk zelf en de rest alleen op een echte Mac te zien.
- **MC-8. De Control Center-extensie mag de hele datamap van de app lezen** (zeker, c).
  `macos/Resources/TandemControls.entitlements:8`. De uitzondering `temporary-exception.files.home-relative-path.read-only` dekt
  de mappen `Tandem/` en `Tandem-Dev/`, dus ook `identity.pkcs8`, `hotspot-phones.secret`, de klembordgeschiedenis en de
  koppelopslag, terwijl de extensie een klein bestand leest. Voorstel: `control-state.json` in de app group-container zetten en de
  uitzondering schrappen. Stand: Open: raakt de entitlements van de extensie, eerst op een echte Mac proberen.
- **MC-9. SSH-knop: de lijst adressen komt van het andere apparaat** (vermoeden, b). `M/Platform/SSHTerminal.swift:15`, `:112`,
  `K/engine.rs:869`. Elk adres dat op poort 22 antwoordt wordt gebruikt (`peer.addrs`; niet nagegaan welke het apparaat zelf
  opgeeft). Een apparaat dat liegt laat zo een eigen machine invullen in een terminal met de naam van een vertrouwd apparaat, en
  `accept-new` onthoudt de sleutel voorgoed. Voorstel: alleen adressen van de levende QUIC-verbinding, het adres in de vraag
  tonen, `StrictHostKeyChecking=ask`. Stand: Open.
- **MC-10. "Download" van een map van een ander apparaat heeft geen grens op diepte, aantal of grootte** (zeker, b).
  `M/Model/FilesBrowser.swift:~263`. `downloadFolder` loopt recursief over `engine.fsList`. Een apparaat met een eindeloze of
  lopende boom laat een klik `~/Downloads` volschrijven, en `FileJob` kent geen annuleren. Voorstel: diepte 32, 50.000 items,
  bytes tegen `DownloadFolder.freeSpace()`, en annuleren; de wandeling als planner in TandemLogic testen. Stand: Gefixt in
  `d0a4fa1d`, tests in `macos/Tests/TandemLogicTests` waar het kon; het merk zelf en de rest alleen op een echte Mac te zien.

**Klein:**

- **MC-11. Instellingen terugzetten en exporteren nemen bijna elke voorkeur mee, ook toegangslijsten en runtimetoestand** (zeker,
  a en b). `M/Platform/SettingsBackup.swift:19`, `:104`, `M/Model/EngineModel.swift:~850`. Een back-up kan
  `pointerShareAllowedDevices` (wie deze Mac bedient), `downloadFolderPath` (bijvoorbeeld `~/Library/LaunchAgents`),
  `mountedDrives` (dan draait `umount -f` op een schijf) en `keepAwakeDisabledSleep` zetten. De export geeft een apparaat in de
  kring `sshUser.<id>`, hotspotnamen en volgorde. Voorstel: van de weigerlijst een toelatingslijst van echte voorkeuren maken;
  nooit toegang, paden en vlaggen terugzetten. Stand: Deels gefixt in `d0a4fa1d`: wie deze Mac mag bedienen, de downloadmap, de
  gekoppelde schijven en de vlag van wakker blijven worden niet meer teruggezet of meegegeven. De rest van de lijst is open.
- **MC-12. Identiteitssleutel en Wi-Fi- en hotspotwachtwoorden zijn gewone bestanden, hoewel de app met Developer ID getekend is**
  (zeker, c). `M/Platform/SecretFile.swift:7`, `HotspotProfiles.swift:16`, `EngineModel.supportDirectory`. `identity.pkcs8` is
  0600 maar leesbaar voor elk proces van de gebruiker en staat in Time Machine; de reden om de sleutelhanger te mijden is weg. De
  klembordgeschiedenis staat met standaardrechten in een 0755-map. Voorstel: de sleutel in de sleutelhanger
  (`AfterFirstUnlockThisDeviceOnly`) met migratie, de datamap 0700, uitsluiten van back-ups. Stand: Open.
- **MC-13. BLE-hub: een vreemde in de buurt kan onbeperkt koppelingen maken en de wachtrij vullen** (zeker, a).
  `M/Platform/BlePeripheralHub.swift:154`, `:53`, `:197`. Elke schrijver krijgt een `Link` voor er iets bewezen is en die
  verdwijnt alleen bij `didUnsubscribe`. Met wisselende adressen groeien `links`, de stroombuffer en het werk per tik (0,4 s).
  Niets lekt, de frames zijn verzegeld. Voorstel: hooguit 8 links, een link zonder apparaat na 20 s weg, `.bufferingNewest(64)`.
  Stand: Open.
- **MC-14. Gespiegelde meldingen: de categorielijst krimpt nooit en categorieen zijn per app gedeeld** (zeker, b).
  `M/Platform/Notifier.swift:151`, `:154`. `appId` komt van de telefoon en alleen de codecategorieen hebben een grens (20). Een
  apparaat dat liegt laat geheugen en het werk per melding groeien, en een nieuwere melding vervangt de knoppen van een oudere in
  het Berichtencentrum. Voorstel: sleutel op een hash van knop-id's en titels, grens rond 30. Stand: Open.
- **MC-15. Wi-Fi: wachtwoord op een opdrachtregel, en aan elk apparaat dat vraagt gegeven achter een vraag zonder afzender**
  (zeker, c en b). `M/Platform/WifiShare.swift:339`, `:196`, `:212`, `M/Platform/HotspotWiFi.swift:53`. Vindt CoreWLAN het netwerk
  niet, dan gaat het wachtwoord via `networksetup -setairportnetwork` in de argumenten (tot 30 s zichtbaar in `ps`). Een apparaat
  met de standaardpermissie `wifi_password` geeft alleen de sleutelhangervraag van macOS, die Tandem noemt en niet het apparaat.
  Voorstel: de terugval weg (zeg "zet Locatie aan"), en eerst vragen "Naam vraagt het Wi-Fi-wachtwoord van X". Stand: Open.
- **MC-16. `mediaOffered` pakt elke keer de focus en heeft geen limiet** (vermoeden, b). `M/Live/LiveManager.swift:322`.
  `handleOffer` roept `NSApp.activate(ignoringOtherApps: true)` ook aan als er al een sessie was, en `MediaOffered` staat niet in
  `trust::needed_for`. Een apparaat dat liegt haalt zo steeds het venster naar voren. Niet gedraaid. Voorstel: alleen activeren
  bij een nieuwe sessie, en hooguit een aanbod per apparaat per 5 s. Stand: Gefixt in `d0a4fa1d`, tests in
  `macos/Tests/TandemLogicTests` waar het kon; het merk zelf en de rest alleen op een echte Mac te zien.
- **MC-17. Updater laat downloads en uitpakmappen in temp, en kan blijven hangen op een pijp die niet leeggelezen wordt** (zeker
  voor het lek, vermoeden voor het hangen, geen aanvaller). `M/Platform/Updater.swift:208`, `:246`, `:303`, `:370`.
  `Tandem-<versie>.zip` en `tandem-update-<uuid>` worden niet opgeruimd. `run` gebruikt een `Pipe` voor stdout en stderr zonder te
  lezen, dus meer dan 64 KB uitvoer houdt `ditto` of `codesign` voor altijd vast. Het script verplaatst met `mv`: op een andere
  schijf laat een onderbreking na `mv "$OLD" "$BACKUP"` geen app achter. Voorstel: `defer` opruimen, uitvoer naar `/dev/null`,
  eerst `ditto` naast de oude app op dezelfde schijf en dan twee keer `mv`. Stand: Open.
- **MC-18. Bestanden die van een ander apparaat geopend zijn blijven in temp** (zeker, c en b). `M/Model/FilesBrowser.swift:240`,
  `M/Platform/ClipboardFiles.swift:19`. `$TMPDIR/TandemFiles/<uuid>/<naam>` blijft dagen staan. `TandemClipboard/Picture.png`
  blijft leesbaar na het verzenden, en twee snelle kopieen delen de naam terwijl de eerste nog gelezen wordt. Voorstel: de mappen
  opruimen bij start en afsluiten, en het plaatje een unieke naam geven en weghalen zodra `finished` meldt. Stand: Open.
- **MC-19. `relaunch` start de nieuwe instantie voor de oude gestopt is** (vermoeden, geen aanvaller).
  `M/Platform/Screen/ScreenHost.swift:750`. `open -n` en dan `NSApp.terminate`, dat op `EngineModel.stop` wacht: even twee
  instanties op dezelfde datamap, identiteit en QUIC-poort, bij `OpenSettings("restart")` (permissie Herstarten) of een eigen
  herstart. Het updatescript wacht wel op het proces-id. Voorstel: dezelfde wachtstap op het proces-id. Stand: Open.
- **MC-20. Privacystandaarden: schermafbeeldingen, gekopieerde bestanden en klembordtekst gaan naar elk apparaat dat aanstaat**
  (zeker, b). `M/Platform/ScreenshotSender.swift:15`, `M/Platform/ClipboardFiles.swift:27`, `M/Platform/Clipboard.swift`.
  `sendScreenshots` staat standaard aan, en een bestand of plaatje dat in Finder gekopieerd wordt gaat naar elk apparaat met
  klembord aan (tot 50 MB, bij de ontvanger standaard automatisch geaccepteerd), ook naar een gestolen apparaat. Er is geen
  melding bij het eerste gebruik en geen schakelaar per soort. Voorstel: een melding bij het eerste gebruik met een schakelaar per
  soort, bestanden en schermafbeeldingen standaard uit. Stand: Open.
- **MC-21. Wat de tests dekken** (klein, geen aanvaller). `macos/Tests/TandemLogicTests`, `macos/Package.swift:62`. Gedekt:
  kalenderwarmte, apparaatvolgorde, sleepregels, hotspotregels, inactieve regels, uitgaande bestanden, onthouden maten,
  `SafeName`, `SudoRule`, versie en updateregels. Niet gedekt: `FilesBrowser.safeName`, `isDirectly` en `runsSomething` (een
  tweede kopie van `TandemLogic/SafeName.swift`, dus de R-B9-fix is ongetest), `tandem://`, KeepAwake, `SettingsBackup.isSetting`,
  `ScreenGeometry`, `Remainder`, `RemoteTracker`, `AnnexB`. Het doel `Tandem` bouwt in Swift 5-modus, dus de `@unchecked
  Sendable`-klassen worden niet gecontroleerd. Voorstel: die logica naar TandemLogic verhuizen en testen, en Swift 6 per bestand
  aanzetten. Stand: Open.
- **MC-22. Namen met omkeer- of onzichtbare tekens worden niet schoongemaakt** (zeker, b en a). `M/Platform/Files.swift:35`,
  `M/Model/FilesBrowser.swift` (`safeName`). `sanitize` haalt alleen `/ \ :`, regeleinden en beginpunten weg. Een naam met het
  omkeerteken U+202E laat in Finder en op de kaart een plaatje zien terwijl het een `.command` is, en nulbreedtetekens maken twee
  namen gelijk. Voorstel: de Unicode-categorieen Cf en Zl/Zp weghalen uit opgeslagen of getoonde namen van andere apparaten, met
  de helper uit MC-21. Stand: Open.
- **MC-23. Logboek: netwerk- en apparaatnamen in het systeemlog** (zeker, geen aanvaller). `M/Platform/Hotspot.swift:342`,
  `M/Platform/Screen/ScreenHost.swift:342`, `:614`, `:667`, `PointerLog`. Wi-Fi- en apparaatnamen staan in het unified log en in
  `pointer.log`. Geen wachtwoorden, sms of klembordtekst in een log gevonden, waar het om ging. Voorstel: `Logger` met `privacy:
  .private` voor namen en SSID's. Stand: Open.

### C-L. Linux en Windows

Niet gelezen: in `W/` de invoervangst, Bluetooth, de sleepkaart, mappen volgen, de Bluetooth-luidspreker, mpris, focus, spelers,
deksel, grabbers en schijfruimte; in `T/` live, handen, geluid, `side.rs`, `arrange.rs`, `edge.rs`, de tray (behalve afsluiten),
de gesprekskaart, media, berichten, `inactive.rs`, energie, opslag, schermafbeeldingen, `insert.rs`, vertalingen en video; de
webpagina's (alleen de genoemde aanroepen) en `scripts/build-windows.ps1` (alleen doorzocht).

**Ernstig:**

- **LW-1. "Gedeelde muis" aanzetten in de instellingen legt de hele app stil (deadlock op de hoofddraad)** (zeker, geen
  aanvaller). `T/commands.rs` (`set_settings`), `T/capture.rs:87`, `:173`, `:483`. Het blok met `state.settings.held()` loopt door
  tot na `patch["pointerShare"]`, en daarin roept `capture::person_wants` via `configure` en `settings::get` hetzelfde slot
  opnieuw aan op dezelfde draad. `set_settings` draait op de hoofddraad: vensters, tray en alle synchrone commands staan stil, en
  op Windows wacht ook de muishaak bij elke schermrand op dat slot. Voorstel: de patch in het blok toepassen en de gevolgen
  (`person_wants`, `side::mouse_turned_on`) erna doen, bij voorkeur als pure `apply_patch`. Stand: Gefixt in `a59e39f8`, tests in
  het bestand zelf (ze draaien op de Mac met `cargo test --offline --lib` in `windows/src-tauri`).

**Middel:**

- **LW-2. Windows: wachtwoorden uit een wachtwoordmanager gaan naar al je apparaten en in de klembordgeschiedenis** (zeker, geen
  aanvaller; c voor het bestand). `W/lib.rs:303`, `T/clip.rs:61`. `clipboard_is_secret()` geeft op Windows `false`, en op Linux
  kijkt hij alleen naar de KDE-hint. Wachtwoordmanagers zetten de formaten `ExcludeClipboardContentFromMonitorProcessing`,
  `CanIncludeInClipboardHistory` of `CanUploadToCloudClipboard`; Tandem leest ze niet, dus het wachtwoord gaat naar elk apparaat
  met klembord delen en staat leesbaar in `clip_history.json` (standaard 250 teksten, 30 dagen). Voorstel: op Windows die formaten
  controleren, als pure `is_secret`. Stand: Open.
- **LW-3. Klembordplaatjes gaan via `/tmp/TandemClipboard` (voorspelbaar, te kapen)** (zeker, c). `T/clipfiles.rs`
  (`copied_picture`). Een tweede gebruiker maakt de map eerder aan en Tandem accepteert hem: schermafdrukken staan leesbaar bij
  die gebruiker, het bestand is te vervangen voor de kern het leest (het gaat dan zonder vraag naar telefoon en Mac), en een
  symlink laat `fs::write` een ander bestand overschrijven. Op Windows is `%TEMP%` per gebruiker. Voorstel: `private::fresh_dir`
  en `private::write_new` met een eigen bestandsnaam per kopie. Stand: Gefixt in `a59e39f8`, tests in het bestand zelf (ze draaien
  op de Mac met `cargo test --offline --lib` in `windows/src-tauri`).
- **LW-4. Datamap en gevoelige bestanden hebben standaardrechten** (zeker voor de rechten, waarschijnlijk voor de blootstelling,
  c). `T/engine.rs` (`build`), `T/history.rs`, `T/logfile.rs`, `T/settings.rs`, `T/sidebar.rs`, `W/portal.rs`. `create_dir_all` en
  `fs::write` geven map 0755 en bestanden 0644. Daarin staan de klembordgeschiedenis (tot 365 dagen), het logboek, de portaltokens
  en de zijbalklijst; op een pc met een thuismap 0755 (Arch, oudere Ubuntu) leest een andere gebruiker dat. Voorstel:
  `private::data_dir` met `DirBuilder::mode(0o700)` en bestanden met 0600. Stand: Gefixt in `0fdb413f`, test in `W/ownonly.rs`.
- **LW-5. Synchrone commands wachten op de hoofddraad (stilstand)** (waarschijnlijk, geen aanvaller). `T/commands.rs`
  (`transfers_trash`, `set_settings`), `T/ssh.rs`, `T/tray.rs:264`. Tauri draait een `pub fn` zonder `async` op de hoofddraad.
  `transfers_trash` start per bestand `powershell` of `gio` (20 bestanden tot een halve minuut); `set_settings` doet via
  `unlock::announce` een `block_on`; `ssh_write` schrijft onder het slot; `get_state` vraagt D-Bus via
  `portal::input_available()`; `quit_app` doet `block_on(engine.shutdown())`. Voorstel: `#[tauri::command(async)]` of
  `spawn_blocking`, en op Windows alle paden in een PowerShell-aanroep. Stand: Open.
- **LW-6. Toetsen en muisknoppen blijven hangen op deze pc als de muis naar een ander apparaat gaat** (waarschijnlijk, geen
  aanvaller). `T/capture.rs` (`see`, `started`). Staat `remote` aan, dan wordt elke toets en knop doorgestuurd en ingeslikt, ook
  het loslaten van wat al beneden stond voor de overgang. Shift of de linkerknop blijft zo op deze pc ingedrukt tot de volgende
  echte druk; Windows (haken), op Linux ook bij Wayland-vangst. Niet op een pc bevestigd. Voorstel: bij `started()` vastleggen wat
  beneden staat (`GetAsyncKeyState`) en daarvan het loslaten niet inslikken. Stand: Gefixt in `a59e39f8`, tests in het bestand
  zelf (ze draaien op de Mac met `cargo test --offline --lib` in `windows/src-tauri`).

**Klein:**

- **LW-7. Windows Wi-Fi: wachtwoord leesbaar in %TEMP%, gedeelde map, race** (waarschijnlijk, c). `W/wifi.rs` (`export`, `join`).
  `netsh wlan export profile key=clear` schrijft het wachtwoord leesbaar in `temp_dir()/tandem-wifi-<pid>`, die `current()` (elke
  10 s), `password()` en `join()` delen. `export()` doet `remove_dir_all`, dus een lopende `current()` kan het profiel van `join`
  wegvegen of `password()` het bestand van een ander profiel laten lezen. Voorstel: per aanroep een eigen map met
  `private::fresh_dir`, het bestand direct na lezen wissen. Stand: Gefixt in `0fdb413f`; de code is alleen voor Windows en is hier
  niet gecompileerd.
- **LW-8. `ShareText` omzeilt de klembordschakelaar per apparaat** (zeker, b). `T/events.rs` (`TandemEvent::ShareText`).
  `clip::apply`, `history::record` en een melding van 200 tekens gebeuren zonder `allowed(app, &from, "clipboard")`, terwijl
  `Clipboard` dat wel doet; de kern geeft `ShareText` geen regel (`trust.rs needed_for`). Een apparaat waarvan het klembord uit
  staat overschrijft het toch en toont een melding met eigen tekst. Voorstel: klembord en geschiedenis alleen met de schakelaar,
  de melding mag blijven. Stand: Gefixt in `a59e39f8`, tests in het bestand zelf (ze draaien op de Mac met `cargo test --offline
  --lib` in `windows/src-tauri`).
- **LW-9. Een apparaat of vreemde kan onbeperkt vraagkaarten en draden laten ontstaan** (waarschijnlijk, b; a bij Quick Share).
  `T/ask.rs`, `T/wifi.rs` (`offered`), `T/quickshare.rs` (`card`). `PENDING` heeft geen grens en de kaart groeit boven het scherm
  uit; elk `TandemWifi::Share` start een draad en een vraag van 120 s (de kern begrenst Wi-Fi `Share` niet), en op Linux komt per
  vraag een kritieke melding. De knoppen van oudere vragen vallen buiten beeld en een echte vraag is niet meer te beantwoorden.
  Voorstel: hooguit 3 openstaande vragen per apparaat en 6 in totaal (de rest meteen Nee), de kaart hooguit 3 hoog. Stand: Open.
- **LW-10. Een ssh-proces blijft draaien als het venster dicht gaat** (waarschijnlijk, geen aanvaller). `windows/ui/js/ssh.js:73`,
  `T/ssh.rs` (`ssh_start`). `ssh_close` op `pagehide` is niet gegarandeerd bij het afbreken van de webview, `Login` bewaart het
  venstergelabel niet en de leesdraad merkt het sluiten alleen bij uitvoer: een stille sessie blijft staan. Voorstel: het label in
  `Login` bewaren en bij `WindowEvent::Destroyed` voor `ssh-*` alle logins van dat label stoppen. Stand: Open.
- **LW-11. Nautilus-script zonder nautilus-python: relatieve paden** (waarschijnlijk, geen aanvaller). `T/sendwith.rs`
  (`handle_args`), `T/lib.rs`. `handle_args` krijgt geen `cwd` (de sluiting in `lib.rs` gooit `_cwd` weg), terwijl Nautilus namen
  relatief aan de huidige map geeft. De draaiende app leest ze vanuit zijn eigen map: niets of een ander bestand wordt verstuurd,
  en een bestand met de naam `--to` of `--key` wordt als optie gelezen. Linux. Voorstel: `handle_args(app, args, cwd)` met
  `cwd.join(p)`, en `--` en `realpath` in het script. Stand: Open.
- **LW-12. Antwoorden op meldingsknoppen zijn te vervalsen door elk proces op de sessiebus** (waarschijnlijk, c).
  `W/notify.rs:23`. De match rule dekt alleen de interface en `ActionInvoked` wordt van elke afzender aangenomen, met kleine
  oplopende id's. Een ander proces van dezelfde gebruiker stuurt `ActionInvoked(id, "allow")` en beantwoordt zo de vraag om
  scherm, muis, Wi-Fi of Quick Share. Linux. Voorstel: de unieke busnaam van de server uit het antwoord op `Notify` onthouden en
  signalen van een andere afzender negeren. Stand: Open.
- **LW-13. GNOME- en KRunner-zoekprovider: elk proces op de sessiebus kan elk resultaat activeren** (zeker, c).
  `W/searchprovider.rs`, `T/desktopsearch.rs` (`activate`). Het id hoeft niet uit een zoekopdracht te komen en de schakelaar per
  soort (bijvoorbeeld `search_files`) wordt niet gecontroleerd. Een ander proces kan
  `action/<apparaat>/wifi|screen|clipboard|ring|extend` doen, een ontvangen bestand laten openen zonder `may_open`, en met
  `GetInitialResultSet` apparaat- en bestandsnamen lezen. Bellen vraagt altijd een klik. Linux. Voorstel: bij `activate` de
  schakelaar en `may_open` controleren, en alleen id's die de laatste `get_initial_result_set` gaf. Stand: Open.
- **LW-14. `Disconnected` van een willekeurig apparaat doet te veel en te weinig** (waarschijnlijk, geen aanvaller). `T/events.rs`
  (`Disconnected`). `input::release_all()` gaat voor elk apparaat (laat een sleep van een ander los), `input::shared_end(&id)`
  ontbreekt (een muis van een oudere Tandem zonder pings blijft "hier" met de randzone zichtbaar) en `pause_for_call` haalt het
  apparaat niet weg, dus muziek wordt na een verbroken gesprek niet hervat. Niet nagegaan of de kern een `Ended` stuurt. Voorstel:
  bij `Disconnected` `shared_end(&id)` en `pause_for_call(.., Ended)`, en `release_all` alleen als `shared_is(&id)`. Stand: Open.
- **LW-15. Updater: dubbele klik, en de versie zit niet in de handtekening** (waarschijnlijk voor de klik, vermoeden voor de
  versie, geen aanvaller). `T/update.rs` (`install`, `fetch_and_check`). Pas in `fetch_and_check` gaat de staat naar
  `Downloading`, dus twee snelle klikken (venster en paneel) starten twee downloads en twee installers. De handtekening dekt
  alleen de bytes en de versie komt uit de tag, zoals R-B11 voor de Mac. Voorstel: onder het slot in `install()` meteen
  `Downloading` zetten, en de getekende tekst `versie|bestandsnaam|sha256` maken. Stand: Open.
- **LW-16. `input::ready()` laat de gebeurtenissendraad tot 2 s wachten** (waarschijnlijk, geen aanvaller). `T/events.rs`
  (`Share::Enter`), `T/input.rs:53`. 40 keer 50 ms slapen terwijl de portalvraag openstaat, op de draad die alle
  kerngebeurtenissen afhandelt (pings, meldingen, overdrachten). Linux (Wayland) en Windows. Voorstel: meteen antwoorden met de
  laatste stand. Stand: Open.
- **LW-17. Een paniek in de LL-haak gooit het hele proces om** (vermoeden, geen aanvaller). `W/imp.rs` (`mouse_hook`,
  `keyboard_hook`), `T/capture.rs` (`see`). De haken zijn `unsafe extern "system" fn`; `see` doet `INNER.lock().unwrap()` en roept
  `arrange::neighbours` en `side::pushed` met het slot vast aan. Een paniek valt door de grens en de app stopt. Windows. Voorstel:
  `catch_unwind` in `tell`, en `INNER` met `unwrap_or_else(PoisonError::into_inner)`. Stand: Open.
- **LW-18. Lock heeft geen rem, Unlock geen bewijs** (zeker, b). `T/events.rs` (`Lock`), `T/unlock.rs` (`lock_now`, `from_afar`).
  Een apparaat met Lock-toestemming kan de pc elke seconde vergrendelen, op de gebeurtenissendraad (`status()` wacht op `loginctl`
  of `rundll32`). `from_afar` vertrouwt het woord van het apparaat: een gestolen ontgrendelde telefoon ontgrendelt de pc, bewust
  (R-B22) maar zonder uitdaging. Voorstel: minimaal 5 s tussen twee keer Lock, en op een eigen draad. Stand: Open.
- **LW-19. Linux: virtuele geluidsapparaten en standaarduitvoer na een crash** (waarschijnlijk, geen aanvaller).
  `T/virtual_audio.rs` (`linux::unload`). Het opruimen draait alleen bij een nette stop (`RunEvent::Exit`) en `PREVIOUS_SINK`
  staat alleen in het geheugen. Na een crash of `kill` met "Tandem Speaker" als standaard gaat het geluid van de pc naar een
  null-sink. Voorstel: de vorige sink in `data_dir/previous-sink` bewaren en bij de start terugzetten als de standaard
  `tandem_speaker` is en er geen uitvoer loopt. Stand: Open.
- **LW-20. Niet-atomaire schrijfacties en overgebleven `lock().unwrap()`** (zeker, geen aanvaller). `T/settings.rs` (`save`),
  `T/history.rs` (`change`), `T/sidebar.rs`, `T/keepawake.rs` (`lid-action.json`). `fs::write` kapt af: een crash halverwege geeft
  een leeg bestand, `settings::load` valt stil terug op standaardwaarden en het volgende `save` overschrijft het kapotte bestand.
  `sidebar.rs` verliest updates van `bookmarks`. Waar `Held::held()` bestaat staat nog `lock().unwrap()` (`settings.rs`,
  `update.rs`, `wifi.rs`, `ssh.rs`, `callcard.rs`, `capture.rs`, `events.rs`, `commands.rs`): een paniek met `settings` vast maakt
  elke latere `settings::get` een paniek. Voorstel: schrijven naar `.tmp` en `rename`, en overal `.held()`. Stand: Open.
- **LW-21. Kale programmanamen en niet vastgezette bouwtools** (zeker, c voor de eerste, geen aanvaller voor de tweede).
  `T/commands.rs` (`to_trash`), `T/sendwith.rs`, `scripts/build-linux-app.sh`. Op Windows zijn `powershell`, `netsh`, `powercfg`,
  `cmd`, `rundll32.exe` en `curl` kale namen; een installatie per gebruiker staat in `%LOCALAPPDATA%`, dus een proces van die
  gebruiker kan er een `powershell.exe` neerzetten. En `npx --yes "@tauri-apps/cli@2"` haalt bij elke bouw de nieuwste 2.x binnen,
  voor de AppImage die gebruikers zelf updaten. Voorstel: volle paden uit `%SystemRoot%\System32` (zoals `update.rs
  curl_program`), en de versie vastzetten. Stand: Open.

### C-W. Workflows, Hub en pakketten

- **CW-1. Acties van derden op een tag in plaats van een vaste commit.** Acties van derden in de workflows stonden op een tag en
  niet op een vaste commit, in jobs die bij de signing-sleutels kunnen (`.github/workflows/*.yml`). Stand: Gefixt in `4d3499d2`;
  `scripts/check-actions-pinned.sh` laat CI falen als er weer een op een tag komt.
- **CW-2. De Hub-container hield alle rechten van root.** `hub/docker-compose.yml`. Stand: Gefixt in `c433f9f4`: `cap_drop: ALL`
  en `no-new-privileges`. Open: basisimages zonder digest, `read_only`.
- **CW-3. De dienst van de daemon is weinig afgeschermd.** `packaging/tandemd.service` heeft alleen `NoNewPrivileges`. Stand:
  Open, klein.

### C-I. Ideeën en wat beter kan

Uit alle bronnen, zonder dubbelen; geen bugs.

- Kern: een verwijderd apparaat dat opnieuw start wordt een kring van één met dezelfde verbrande sleutel en koppelen faalt met een
  technische zin; maak een nieuwe identiteit en zeg dat.
- Kern: verwijderen is best effort; toon welke apparaten het overnamen en welke het nog niet hoorden.
- Kern: de verklaringenopslag krimpt nooit (elke hernoeming blijft); gooi namen weg die een nieuwere verving.
- Kern: bij elk verschil sturen beide kanten de hele set; stuur eerst de ids en dan alleen wat de ander mist.
- Kern: koppelen met een getypte code probeert aankondigers na elkaar met lange wachttijden; probeer ze tegelijk.
- Kern: een gebeurteniskanaal van 2048 voor alles; een uitbarsting kan een "klaar" voor een trage app wegduwen; houd wat moet
  aankomen gescheiden.
- Kern: elke `Status` van een ander apparaat vuurt `DevicesChanged`, ook zonder verandering; eerst vergelijken.
- Kern: koppelen en leden delen een pool van 16 accepteerplekken; geef koppelen een eigen kleine pool.
- Data: `transfers()` kloont het hele journaal een paar keer per seconde bij voortgang; geef een lichte samenvattingsaanroep.
- Data: `send_files` en `short_of_space` lopen mappen af op de thread van de aanroeper; naar `spawn_blocking`.
- Data: een lijst van een grote map leest en sorteert de hele map per pagina van 4000 (`K/files.rs:814`); de lijst kort bewaren of
  op naam pagineren.
- Data: tijdens de Quick Share-vraag wordt niets van de afzender gelezen, dus een annulering laat de vraag twee minuten staan.
- Data: Quick Share heeft geen vrije-ruimtecontrole voor een ja en geen groottegrens; toon het totaal en weiger wat niet past,
  zoals P5.
- Data: `health.cbor` wordt per batch heel herschreven met fsync op de berichtenlus; blocking thread, een keer per sync.
- Data: namen van andere apparaten gaan ruw over de FFI en elke app maakt ze zelf schoon; een keer in de kern (R-V6).
- Data: `traffic_summary` leest tot 30 MB JSON-regels op de thread van de aanroeper; blocking thread of uurtotalen.
- Android: zes lussen kijken elke 5 tot 60 s opnieuw voor het hele leven van het proces (`A/engine/FeatureReport.kt:39`,
  `A/messages/SmsBridge.kt:69`, `A/hotspot/HotspotModule.kt:139`, `A/hotspot/ShizukuClipboard.kt:68`,
  `A/media/MediaMirror.kt:115`, `A/mirror/ListenerWatchdog.kt:30`); een tik, geen met scherm uit.
- Android: Quick Share kopieert elk bestand heel naar de cache (`A/quickshare/QuickShareHost.kt:257`); verstuur vanaf de
  descriptor.
- Android: in Bestanden draait een upload bij sluiten op de thread van elke lees (`A/files/TandemDocumentsProvider.kt:184`); eigen
  thread en voortgang.
- Android: de bron van een verstuurd bestand wordt teruggevonden op naam en grootte (`A/engine/EngineHost.kt:644`); sleutel op
  aanbod en nummer.
- Android: een antwoord of knop op het horloge terwijl de telefoon buiten bereik is wordt zonder woord weggegooid
  (`H/notify/ActionReceiver.kt:19`); bewaren of het zeggen.
- Android: de telefoon houdt de hele horloge-app in het geheugen na een update (`A/watch/WatchUpdater.kt:64`); verstuur vanaf het
  bestand.
- Android: een koppellink van buiten raakt kwijt als de telefoon draait terwijl de vraag openstaat
  (`A/ui/screens/PairScreen.kt:222`); `rememberSaveable`.
- Android: de toetsen van een gedeeld Mac-toetsenbord worden als US-indeling getypt (`A/live/MacKeyText.kt`); stuur de tekst van
  de toets mee.
- Android: `Theme.kt:60` leest het uiterlijk met `runBlocking` op de hoofddraad bij elke activity; een hete flow in de graph.
- Horloge: de update blijft op "bevestig" hangen als de melding weggeveegd wordt (`H/update/SelfUpdate.kt:119`).
- Horloge: voortgang op de pols loopt over in een `Int` bij downloads in bytes (`A/watch/WatchNotifications.kt:114`).

**Nieuwe functies (ideeën, niet gebouwd):**

- AirPlay-ontvanger op Android, Linux en Windows: wordt gebouwd in een eigen sessie (branch `claude/airplay`), wacht op Mark.
- "Dit apparaat is gestolen": een knop die een apparaat verwijdert, op non-actief zet en het zijn Tandem-gegevens laat wissen
  zodra het nog een keer verbinding maakt.
- Een kringlogboek op elk apparaat: wat geweigerd is door de permissies, wie gekoppeld en verwijderd is, en welk apparaat om de
  microfoon, het scherm of het wifi-wachtwoord vroeg.
- Permissies met een einddatum, voor een apparaat van een gast.
- Een nieuwe kring maken en de apparaten laten meeverhuizen, voor na een incident (nieuwe sleutels, de oude kring vervalt).
- Horloge: de stroomtelling die het horloge al bijhoudt als pagina op de telefoon ("wat kost wat"), en een zuinige stand (alleen
  gesprekken en luide meldingen).
- De tests van de Linux- en Windows-app ook in CI draaien: ze draaien op een Mac, maar geen workflow draait ze.
- Bij wederzijds verwijderen wint het apparaat dat het eerst in de kring kwam (zie KV-2).

## Review van de hele code (2026-11-14, op main 26c8f3bd): voorstellen, en wat Mark koos (R-P)

Alleen gelezen, niets gebouwd of gedraaid. Elk punt heeft een vast nummer (R-B bugs en beveiliging, R-D slepen en neerzetten,
R-V verbeteringen, R-I ideeen, R-T testen, R-P gekozen en bouwplan), zodat een agent ernaar kan verwijzen. Per punt: waar,
wat er misgaat, hoe je het merkt, voorstel. Zekerheid: **zeker** (de code doet dit, gelezen van begin tot eind), **waarschijnlijk**, **vermoeden** (pas te
zien op een echt toestel). Binnen elke groep van ernstig naar klein. Een punt gaat eruit zodra het gebouwd en op een echt toestel
gezien is. Niet meegenomen: de hartslag van de verbindingen met het scherm uit en de vraag bij grote bestanden op mobiele data
(andere sessie). Niet gelezen: de horloge-app, de extensies van de Mac (camera, geluid, File Provider), de schermkijker en
encoders, sms, hotspot en Shizuku, Health Connect.

Korte paden: `K/` = `crates/tandem-core/src/`, `M/` = `macos/Sources/Tandem/`, `T/` = `windows/src-tauri/src/`,
`W/` = `windows/src-tauri/winsys/src/`, `A/` = `android/app/src/main/java/nl/markmaaktmedia/tandem/`.

**Stand 2026-11-14, avond.** Gebouwd en samengevoegd in main (PR 4, 5 en 6, changelog 0.3.17), en nog niet op een echt toestel
gezien behalve waar het erbij staat: R-B1, R-B2, R-B3, R-B4, R-B5 (gezien: de dev-app schrijft de sleutel), R-B6 met R-V7, R-B7,
R-B8, R-B9, R-B14, R-B15, R-B17, R-B20, R-B25 (zonder de interne acties van `MainActivity`), R-B27 (zonder de buffer in
`FsClient::read`), R-D1, R-D2, R-V6 (alleen apparaatnamen), R-V8, en P1, het overdrachtsboek (zie `docs/TRANSFERS.md`, daar staan
ook de lijsten "klaar als" voor P2, P3, P3b, P4 en P9). Die punten staan hieronder nog uitgeschreven tot ze op een toestel gezien
zijn. De redenen "declined" en "expired" die de kern nu geeft zijn in alle vier de apps vertaald.

**Ronde 2, voor een deel samengevoegd (PR 10, 11 en 12).** Ook nog niet op een echt toestel gezien, behalve waar
`docs/TESTLIJST.md` het zegt: R-B10, R-B18, R-B19, R-B21, R-B24, de rest van R-B25 (de interne acties van `MainActivity`), R-B28,
R-B29, R-B32, R-D11, R-V1, R-V3, R-V4, het Linux-deel van R-V5 (deksel, vergrendeling en slaap komen van logind), en de updatebanner
die de navigatie verschoof. Los daarvan (PR 13): de knop Zacht wekken is van de horlogekaart af, de schakelaar in de instellingen
blijft. Ook samengevoegd (PR 15): R-V12, en P2 en P5 in de kern met de Mac als voorbeeld. De schermen van P2 en P5 voor Android
en voor Linux en Windows volgen in ronde 3 (b); hun changelogregels komen er dan bij.

**Ronde 3, voor een deel samengevoegd (PR 17 en 18, changelog 0.3.18).** PR 17: het Mac-deel van R-B35, en R-B11, R-B16, R-B23 en
R-B26, met een nieuw doel `TandemLogic` voor logica die zonder AppKit te testen is. PR 18: de schermen van P2 en P5 op Android. Nog
bezig: niets meer van ronde 3. Samengevoegd: PR 19 (R-V13, P3 en P3b in de kern en op de Mac; de wachtrij staat uit tot een app hem
aanzet met `set_queue_offline`, nu alleen de Mac), PR 25 (R-B31: het merk alleen op wat iets kan starten), PR 21, het slepen op de Mac (R-D5 tot R-D8, R-D12, R-D13 en R-D16; van
R-D17 loopt het lezen van de sleep nog op de hoofdlus, en R-D18 houdt de sleep niet in leven als het sturen mislukt), en PR 22: P2, P5
en R-B35 op Linux en Windows. Klein vervolg uit PR 22: een schijf die niet meer te lezen is meldt een heel groot getal als vrije
ruimte, omdat de kern "onbekend" niet opnieuw kan horen (`T/storage.rs`, `UNKNOWN`); beter is een kern die dat wel kan.

**Releases.** `v0.3.16` en `v0.3.17` zijn getagd maar niet uitgekomen: Apple weigert het notariseren van de Mac-app met "A required
agreement is missing or has expired". Mark moet de nieuwe overeenkomst van het Apple Developer Program accepteren; daarna kan de
mislukte job van de release-run opnieuw. Opgelost op 2026-11-14: Mark accepteerde de overeenkomst en `v0.3.18` is uitgekomen, met
alles tot en met PR 22.

**Na 0.3.18, in 0.3.19.** Samengevoegd: PR 24, het nieuwe ontwerp op Linux en Windows (een zijbalk die inklapt, de apparaatpagina,
Gedeeld met een voorbeeld ernaast, Instellingen in zeven onderwerpen; alleen `windows/ui`, de Mac volgt in een eigen sessie), en PR
26 (R-B37, zie daar). Ronde 4 (b) loopt nog.

**In 0.3.20.** Samengevoegd: PR 27 en 28 (ronde 4 (b): de schillen van P3 en P3b en R-V13 op Android en op Linux en Windows; de
wachtrij staat nu in alle vier de apps aan), PR 30 (R-D4 a en b op Android: neerzetten op een apparaatkaart en ontvangen bestanden
eruit slepen; dat een andere app het bestand aanneemt is niet tot het eind gezien, en R-D4 c, de kaart naast de aanwijzer van de
gedeelde muis, is nog open) en PR 29 (Mac: de updatekaart in de zijbalk kapt niets meer af, en een rij Berichten voor alle telefoons
met wisselen op de pagina). Ook PR 34: de maandkalender van Gezondheid als gekleurde tegels in alle drie de apps, de crash bij
terugbladeren (Android: de dagen van de vorige maand bleven even staan onder de nieuwe maand) en de stappentegel op de horlogekaart
die ook bij nul stappen staat. Nog open: PR 31, de Mac in het nieuwe ontwerp. Nagelezen zonder gevonden terugval, maar het hele
hoofdvenster is nieuw en nog niet op echt glas of in beweging gezien; het wacht op negen kleine punten en op een keer proberen door
Mark, daarna in 0.3.21.

**In 0.3.21.** Samengevoegd: PR 32 (R-B12, R-B13 en de rest van R-B27), PR 33 (R-B30, R-B34 en vastere tests voor R-B36), PR 35
(R-B33: de Mac meet de schijf van de downloadmap en de kern kent "onbekend"), PR 37 (R-D9, het Mac-deel van R-V5 en R-D18) en PR 38
(R-V14). Niet gedaan omdat het geen kleine ingrepen zijn: R-V2 en R-D20. R-D17 is niet gemeten; er staat nu wel een logregel voor
trage muisgebeurtenissen (`pointer-share.log`). Open als PR, nagelezen en wachtend op de laatste fixes of op samenvoegen: PR 36 (P6,
de poort in de kern, 12 toestemmingen, alles standaard aan), PR 39 (P4, kern), PR 40 (P9, kern, na 39), PR 42 (R-V15) en PR 31 (de
Mac in het nieuwe ontwerp). Nog na te lezen: PR 41 en 43 (de pagina Circle op Linux en Windows en op Android). De Mac-schillen van
P4, P9 en Circle wachten op PR 31.

**Keuzes van Mark op 2026-11-15.** Circle wordt ontwerp C (vier gekleurde groepen met de apparaten als ronde schakelaars, en de
lijst met niveaus), zonder eigen rij in de zijbalk: in Instellingen onder Apparaten, met Circle als kleine tweede naam, en op de Mac
ook een regel in het menu Tandem. Mappen (P4): een map komt alleen onder zijn eigen naam in Downloads als hij heel is; stopt de
verzender, dan verdwijnt wat al binnen was; mislukt een bestand voorgoed, of verloopt de vraag verder gaan of weggooien, dan komt
wat er is als "Naam (onvolledig)". Die twee laatste regels zijn door de bouwsessie gekozen en door de sturende sessie aangehouden;
Mark kan ze nog omgooien.

**Mac-ontwerp (PR 31), punten van Mark na zijn proef in de Dev-app, in bewerking.** De hoeken van het zijbalkvlak volgen het venster
(gedaan). Verder: het gekozen vlak in de zijbalk moet glijden in plaats van twee losse vlakken; het label "Put it right" valt over
het plaatje van de zijde; de debugstand moet een venster met testapparaten tonen; Scherm en bediening heeft te veel opties ineens;
een icoonfamilie voor alle apparaten met veel minder verloop, hetzelfde icoon in de zijbalk en in de kop, en een rond horloge in
plaats van het Apple Watch-icoon; kop en speler van de apparaatpagina rustiger en zonder paarse kaart; de knop rechtsboven op
Klembord zegt niet wat hij is; het wisselen tussen apparaten vervormt lelijk, vooral tussen een apparaat met en een zonder speler.
Pas samenvoegen na Marks akkoord.

**Na het schrijven van 0.3.21.** PR 36 (P6, de poort in de kern) is toch nog voor de tag samengevoegd en zit in 0.3.21; je merkt er
niets van tot een app iets instelt. De updatekaart in de zijbalk van de Mac is in 0.3.20 niet opgelost: `ViewThatFits` koos in de
echte zijbalk toch de ene regel, dus de tekst werd weer afgekapt. De kaart krijgt daarom altijd twee regels (woorden, dan de
knoppen).

**In 0.3.22.** PR 44 (de updatekaart op de Mac altijd op twee regels) en PR 45 (het menubalkpaneel toont een verstuurd bestand kort,
met een vinkje en zonder balk). Beide alleen gebouwd.

**In 0.3.23.** PR 42 (R-V15, accu onderweg; nagelopen, main erin gemerged, kerntests lokaal groen en CI groen), PR 41 en 43 (de
pagina Circle op Linux en Windows en op Android, met de regel over de standaard van Bestanden die Mark vroeg), PR 46 (R-I33, kern: een
naam voor de hele circle; de schermen "Instellingen van dit apparaat" volgen), PR 39 (P4, mappen als mappen, kern) en PR 40 (P9, sturen
via een ander apparaat, kern; de drie punten uit de review gedaan). Alleen gebouwd. Mark wilde eerst de punten van PR 31 erbij, maar koos
daarna voor nu uitbrengen: PR 31 komt in de release erna. Mark meet de accu opnieuw met de sessie
`local_1ec53a59-7b07-495f-a3e3-b35f368900dc`.

**In 0.3.24.** PR 47 (de horlogekaart toont altijd een slaaptegel naast de stappen, op alle platforms) en PR 48 (R-V15: een verkeerslog
in de kern, een bestand per dag in `traffic/`, 14 dagen en hooguit 30 MB per map, zonder timer of wake lock van zichzelf; op Android
ook in `/sdcard/Android/data/nl.markmaaktmedia.tandem/files/traffic`). Nagelopen: geen lock vast bij het wegschrijven, verzenden wacht
niet op de schijf, geen adressen of inhoud in de regels. Alleen gebouwd en door CI getest. Open puntje: op Android loopt de grens van
30 MB per map, dus met de kopie voor `adb pull` kan het samen 60 MB zijn. Mac, Linux en Windows geven scherm, netwerk en batterij
nog niet door aan het log.

**In 0.3.30 tot en met 0.3.33.** 0.3.31: PR 55 en 56 (kant kiezen en Instellingen onderaan op Linux en Windows). 0.3.32: PR 57 (hartslag nu en
uren op de hartkaart, Android en Windows/Linux), PR 59 (accu-logboek en zuinige verbinding van het horloge, R-V18 tweede ronde), PR 58 (de speler
op een eigen kaart, Android) en PR 31 (het Mac-ontwerp, R-D22 gedaan). 0.3.33: PR 60 (één tonale updatekaart op Mac, Linux en Windows) en PR 61 (Android op de gedeelde markupdate-module van Keeper).

**In 0.3.25 tot en met 0.3.29.** 0.3.25: PR 49 (horloge: SendGate, het scherm als bron voor de live hartslag, 15 minuten aan en 30 uit).
0.3.26: PR 50 (hotspot per telefoon, bedtijdmuziek) en PR 51 (R-V19, een nieuwe telefoon of hotspot meldt zich bij de Mac). 0.3.27: PR 52
(passieve hartslag en stappen op het horloge). 0.3.28: PR 53 (R-V15 deel 2: een adres telt pas na twee gelijke blikken, een scherm aan
telt niet als netwerkwissel, covers niet opnieuw, `mobile` en `costly` los). 0.3.29: PR 54 (alle voorkeuren van een apparaat in een groep op
Android; een ontvangen foto, Quick Share-tekst en tekst van de telefoon komen niet meer als klembord terug). PR 31 (Mac-ontwerp) zat in geen
van allen en is later als 0.3.32 uitgebracht (R-D22).

**Open, voor wie verder gaat (stand 2026-11-15, nacht).** PR 31 (de Mac in het nieuwe
ontwerp) botst met main; de sessie bouwt de punten 5 (een icoonfamilie), 6 (rond horloge), 7 (kop en speler), 8 (een woord bij de knop
van Klembord), 9 (het wisselen tussen apparaten) en bij punt 5 nog dit van Mark: het grote icoon in de kop heeft een andere stijl dan de kleine in de zijbalk en moet dezelfde familie zijn, zonder gradient; bij punt 7 nog: de tegel Steps op de kaart Health is hoger dan de tegels Last night en Heart rate now door zijn grotere icoon in een ring; alle drie even hoog en hetzelfde icoon; en een nieuw punt van Mark: de tabs van de speler (Spotify, Pocket Casts) morphen mee als de vensterbreedte verandert, terwijl de rest dat niet doet; dat moet zonder en merget main zonder force push, en meldt dan dat de Dev-app voor Mark openstaat.
Pas samenvoegen na Marks akkoord. Mark wil ze in de release na 0.3.23. Daarna de Mac-schillen van P4, P9, Circle (ook een regel in het menu Tandem) en R-I33 ("Instellingen van
dit apparaat" op elke apparaatpagina), en op Android en Linux en Windows de rij "Instellingen van dit apparaat" van R-I33.

Gevonden bij het nakijken van die PR's, nog te doen:

- **R-D22. Mac-ontwerp (PR 31): de bovenkant van de apparaatpagina eerst goed bekijken voordat het in een build komt** (gedaan 2026-11-21: Mark heeft live in de Dev-app meegekeken en de kop goedgekeurd: naam en systeem met versie, "Verbonden" als rustige pil in de hoek, tegels voor accu, netwerk en geluid of vrije ruimte, de speler als eigen kaart, Settings for this device als eigen kaart en laag over het venster; daarna "alles bij elkaar zetten en een nieuwe release". Oorspronkelijk: Mark,
  2026-11-16: "nu is het lelijk"). Het gaat om de kop van het apparaat naast de speler: de kaart is leeg boven en onder de inhoud
  sinds de pillen eruit gingen, en een poging om ze terug te zetten is op zijn verzoek gestopt. Vóór PR 31 wordt samengevoegd: eerst
  een paar voorbeelden van de kop (met pillen voor verbonden, route, ms en laden; met systeem en versie; met en zonder speler
  ernaast, licht en donker) aan Mark laten zien en hem laten kiezen, pas dan bouwen. PR 31 gaat niet in een release voordat Mark de
  bovenkant heeft goedgekeurd.

- **R-D21. Linux en Windows: dezelfde overgang als de Mac bij het wisselen van pagina** (wens van Mark, 2026-11-16). Op de Mac (PR
  31, commits `94c69597` en `4cfd9f34`) is het wisselen tussen apparaten en pagina's een rustige beweging: de hele pagina vloeit
  kort over (ongeveer 200 tot 250 ms) en schuift een paar punten mee in de richting waarin je in de zijbalk klikt, er vervormt niets
  (geen kop die van halve naar hele breedte rekt, geen accuring die van de ene waarde naar de andere draait, geen kaart die groeit
  terwijl de inhoud nog de oude is), en het gekozen vlak in de zijbalk glijdt mee als een vlak. Vooral tussen een apparaat met en
  een zonder speler. Met verminderde beweging alleen overvloeien. Hetzelfde in `windows/ui` (de zijbalk van PR 24, `pages.js`, de
  overgangen die daar al zijn); Android heeft zijn eigen navigatie en hoort hier niet bij.

- **R-I33. Instellingen van een apparaat op zijn eigen pagina, met de naam aanpasbaar vanaf elk apparaat** (wens van Mark,
  2026-11-15). Op de pagina van elk apparaat komt een rij "Instellingen van dit apparaat" (de Mac heeft die nu alleen op de pagina van
  het horloge, `M/UI/WatchDetail.swift`). Daarachter staat alles van dat apparaat wat niet al op de apparaatpagina zelf staat (daar
  blijven de positie en "toon zijn meldingen"): de naam, het icoon, wat het mag (de details van Circle, ontwerp C) en verwijderen. De
  naam geldt voor de hele circle: wie hem aanpast, past hem voor alle apparaten aan, ook op het apparaat zelf. Voorstel: een
  gebeurtenis in het circle-logboek achter een capability, met de eigen naam van het apparaat als terugval voor oudere versies. Op
  alle vier de platforms; hoort bij ronde 4 (c), na de pagina Circle.

- **R-V15. Onderweg op mobiele data houdt Tandem de telefoon wakker** (gemeten door Mark op 2026-11-15: scherm uit 260 mA, de CPU
  90% van de tijd wakker, 11% accu in 4 uur; thuis 65 mA). Gevonden in de code: de Mac stuurt elke 60 s zijn hele status, ook zonder
  verandering; apparaten die weg zijn worden steeds opnieuw gebeld (maximum 15 minuten, en elke netwerkwissel begint opnieuw, ook via
  `notice_new_addresses` elke 5 s, zonder te letten op scherm uit of mobiele data); `MediaMirror` stuurt de spelerslijst bij elke
  callback. Wat de telefoon in die meting precies zo vaak stuurde is niet bewezen. PR 42 lost de drie op (status alleen bij
  verandering met elk kwartier een volledige, lang weg zijnde apparaten zelden bellen, spelerslijst alleen bij een echte wijziging) en
  zet een teller per soort bericht en een regel per belpoging in het logboek (`adb logcat -s Tandem`). Nagelezen: het wacht op fixes,
  omdat opnieuw verbinden in twee gevallen trager werd. Daarna opnieuw meten.

  Stand 2026-11-17: gemeten met 0.3.23 op de telefoon en de Mac (16 en 17 november, onderweg op mobiele data): onveranderd, scherm
  uit 195 tot 207 mA, CPU ongeveer 80% wakker, de radio 99% actief, 950 tot 1.600 wekmomenten per uur van het modem. Tandem in de
  tunnel: rx 6.811 en tx 13.579 pakketten op een dag, meer dan op 15 november. De besparing van PR 42 is dus niet de oorzaak, of
  niet de hele. In logcat vond de meetsessie geen enkele regel met tag `Tandem`; de kern logt in de release op info met die tag
  (`K/ffi.rs` `tandem_init_logging`), maar alleen bij gebeurtenissen, en de buffer van de Oppo bewaart maar een paar minuten.
  Daarom heeft 0.3.24 een verkeerslog op schijf (PR 48); de meetsessie leest daarmee na een nacht uit wat er verstuurd werd.
  Volgende stap: de teller per soort bericht en per apparaat (`K/sent_tally.rs`) ook optellen sinds een tijdstip en die totalen in
  de app laten zien (een rij onder Over of Diagnose, met kopiëren) en wegschrijven in de externe bestandenmap van de app, zodat ze
  na een dag onderweg met `adb pull` te lezen zijn. Pas daarna verder bouwen aan de besparing.

  Stand 2026-11-18 (meetsessie, 0.3.25 met het verkeerslog, 1,5 uur scherm uit onderweg op mobiel): het log kost niets (geen alarm- of
  job-wake locks van Tandem). Verbruik 254 mA, modem 430 tot 700 wekmomenten per uur (was 1100 tot 1600), maar de radio slaapt nog
  niet: 150 tot 270 QUIC-pakketten per 5 minuten met het scherm uit. Wat het log laat zien, in volgorde van vermoedelijk belang:
  1. De Mac-verbinding wisselt onderweg zo'n 20 keer in een uur ("closed here", afwisselend route other en tailnet; soms twee
     verbindingen in dezelfde seconde, dialer false en true). Elke nieuwe verbinding stuurt alles opnieuw (Introduce, BleKey, Focus,
     HealthHave, MediaPlayers, MediaArt twee keer, Status: samen ongeveer 15 KB).
  2. `network_changed` 108 keer in 3 uur, tot 16 per kwartier. Vermoeden: elke melding laat een werkende verbinding sluiten of opnieuw
     kiezen en zet de backoff terug. Voorstel: debouncen, alleen reageren als het onderliggende transport of de adressen echt
     veranderen, een werkende verbinding eerst een Ping geven of laten migreren in plaats van sluiten.
  3. De Mac pingt soms elke 4 s (63 tot 77 ontvangen Pings per 5 minuten, thuis 0 tot 4), en de telefoon antwoordt elke keer. Uitzoeken
     waarom (na migratie of verlies?).
  4. De Linux-laptop (weg voor dagen) is 22 keer gebeld, elke 5 tot 10 minuten, ook op mobiel met het scherm uit, want `costly` was
     false: `ctx.metered` is false omdat het standaardnetwerk de Tailscale-VPN is. `ctx.network="mobile"` klopt wel. Voorstel: `costly`
     op het transport baseren (mobiel), niet alleen op metered.
  5. Dials naar de Mac: 55 mislukt en 13 gelukt, naar de Xperia 56 mislukt en 3 gelukt: kijken of parallelle routepogingen als mislukt tellen.
  6. Bij opnieuw verbinden niets sturen dat niet veranderde (Introduce, MediaArt).
  Nog niet gemeten: een nacht van de lader.

  Stand 2026-11-18, deel 2 (gebouwd, 0.3.28; wacht op een nieuwe meting op de Oppo). Wat de oorzaken bleken, uit het log en de code:
  1. 91 van de 108 `network_changed` kwamen binnen 1,5 s na een scherm-aan: `StatusReporter` riep bij `ACTION_SCREEN_ON` en
     `USER_PRESENT` `onNetworkChanged()` aan. Elke melding liet `hurry_with` lopen, en dat doet `probe_sessions()`: elke werkende
     verbinding kreeg een Ping en werd na 3 s zonder Pong gesloten ("path lost", log "closed here"). Op een slapende mobiele radio
     haalt een Pong dat vaak niet: 12 van de 23 verbindingsverliezen kwamen 1,4 tot 3,0 s na een `network_changed`. Elke nieuwe
     verbinding stuurde daarna alles opnieuw (punt 1 en 6).
  2. Het 4 s-pingpad van de Mac: `PointerShare.reconnectAway` riep bij elke tik van 3 s `networkChanged()` aan zolang de aanwijzer
     aan de rand stond, dus telkens `probe_sessions()`. De adressenlijst wisselde niet (`notice_new_addresses` is niet de oorzaak).
  3. `costly` was `quiet && metered`: `quiet` sprong bij elk scherm-aan terug naar false, en `metered` werd kort false als de
     Tailscale-VPN opnieuw verbond (de capabilities van het actieve netwerk hadden dan geen CELLULAR). Lang weg zijnde apparaten werden
     alleen op `quiet && metered` tegengehouden.
  Wat er nu anders is. De kern kijkt zelf naar de adressen (`reach.rs`, `AddressWatch`): alleen een andere set die twee kijkjes van 5 s
  gelijk blijft telt als netwerkwissel, of meteen als de app het meldt en de set echt anders is. Een melding zonder andere adressen doet
  niets: geen Ping, geen backoff terug, geen verbinding dicht. Een scherm dat aan gaat probeert alleen apparaten die weg zijn (een
  `try_away` met eigen maximumtempo van 60 s, op de Mac-aanwijzer 5 s) en bellen niet. `probe` houdt zich aan de wachttijden van het
  hartslagplan (5 of 15 s, een herhaling), slaat een verbinding over die de afgelopen 3 s nog iets zei en vraagt dezelfde verbinding
  hooguit elke 20 s. Slaap herkent de kern met `woke_from_sleep()` (Mac `didWake`, Windows deksel) en op computers met de wandklok
  tegenover de monotone klok; op Android en iOS niet, daar zegt de klok niets. Lang weg zijnde apparaten worden op mobiele data niet
  gebeld (tenzij de gebruiker erom vraagt), en `NetworkCost.costly` in de Android-schil kijkt naar het onderliggende transport en
  houdt de vorige waarde vast als de VPN heen en weer flapt. MediaArt wordt per apparaat en per draai van de andere app onthouden
  (`ArtHeld`, `Hello::boot_id`) en na een nieuwe verbinding niet opnieuw gestuurd, zodra de eerste verbinding minstens 10 s leefde.
  Gemeten op een Android-emulator (Pixel 7, Android 16) met een `tandemd` als Mac, 6,5 minuten, 13 keer scherm uit en aan en twee
  keer wifi uit en aan, oude bouw (0.3.26) tegenover nieuwe bouw, zelfde scenario: Pings van de telefoon 17 tegen 0, berichten
  ontvangen 27 tegen 6, een verbinding in beide gevallen (niets verloren, geen nieuwe dial). `network_changed` in het log 27 tegen 1
  (alleen koppelen): dat is geen gelijk getal, want een scherm dat aan gaat meldt zich niet meer als netwerkwissel (de oude bouw
  telde twee per scherm-aan, 13 keer 2 is 26). De wifi-wissels gaven de emulator in beide bouwen geen enkele systeemmelding, dus
  daar is niet mee gemeten of een echte wissel nog doorkomt. Daarvoor: de test `a_move_to_another_network_asks_the_connections_and_lets_go_of_the_one_that_is_silent`
  (kern, met nagebootste adressen: dezelfde adressen vragen niets, andere adressen vragen elke verbinding en laten de stille los),
  en het log van de Oppo met 0.3.25 (6 keer `source: addresses` in 3,3 uur, dus het opsommen van de adressen werkt op een echte
  telefoon). De emulator heeft geen mobiele radio en geen Tailscale: het verbruik in mA en het sluiten op een slapende radio zijn
  daarop niet na te bootsen. Dat meet de Oppo.
  Nog open: (a) de dials naar de Mac die mislukken (punt 5) zijn niet onderzocht; (b) de Status (ongeveer 265 B) die bij elk scherm
  aan of uit naar elke verbinding gaat blijft het grootste deel van het verkeer van de telefoon met het scherm aan en uit: een kleinere
  melding alleen voor `quiet` kan; (c) de catch-up berichten bij het verbinden (Status, Focus, HealthHave, BleKey, Wifi, Introduce)
  worden nog steeds opnieuw gestuurd, alleen MediaArt (twee keer 12 KB) niet; (d) op de directe route `other` kan een NAT-tabel de
  verbinding in de stille stand (240 s tussen twee heartbeats) vergeten: staat het log nog vol "closed here" met afstanden van rond
  de 240 s, dan is de heartbeat in de stille stand te ruim voor die route.
  Meting van 0.3.28 (Oppo, 2026-11-19, 14:41 tot 15:10, mobiel, wifi uit, Mac wakker, ProtonVPN op de Mac uit, zie R-V20): een verbinding,
  geen disconnects, 0 lost, rtt 33 tot 46 ms. Scherm uit per 5 minuten: 1 Ping/Pong, 2 tot 3 Status en 21 tot 48 udp-pakketten. Stroom met
  het scherm uit 162 mA over 22 minuten (254 mA op 0.3.25 met verbonden Mac; 131 tot 158 mA zonder verbinding): te kort voor een harde
  conclusie, mobiele radio 94% actief. Nog te meten: een lange rit onderweg. Het open punt Status bij elk scherm aan/uit is bevestigd (3
  Status, 1,8 KB, bij scherm uit om 14:52).
  Avondmeting 0.3.28 (2026-11-19, 18:01 tot 22:37, mobiel, scherm uit, Mac via de tailnet verbonden, 2 disconnects): 221 mA over 3,2 uur,
  CPU 96% wakker, radio 93% actief (muziek en Snapchat/WhatsApp vertroebelen het). Mark wil eerst betere metingen, nog niets bouwen. Uit het
  telefoonlog (27 buckets met scherm uit op mobiel) een verdachte: in 15 van de 27 staan precies rond 9 QUIC `ping`-frames die de telefoon
  stuurt (tx), met 40 tot 50 udp-pakketten en bijna geen berichten van de app (bijvoorbeeld 18:53: twee Pong, 9 ping, 44 pakketten). Dat zijn
  waarschijnlijk quinns eigen MTU-probes: `MtuDiscoveryConfig` staat op de standaard (`upper_bound` 1452, `interval` 600 s, 3 herhalingen per
  verloren probe) en `tls::transport` zet er niets aan. Een tailnet heeft MTU 1280 (UDP-lading 1232 over IPv6), dus elke probe boven de 1232
  gaat verloren, wordt drie keer herhaald, en dat geeft per ronde van 10 minuten ongeveer 8 tot 12 pakketten van ruim 1200 B plus de
  tijdouts die daarop volgen. Eén pakket per paar seconden houdt een LTE-radio wakker. Mogelijke kleine oplossing (niet gebouwd): `upper_bound`
  1232, of de ontdekking uit toen de route een tailnet is of de telefoon stil is; kost op wifi een paar procent snelheid bij grote bestanden.
  Te controleren: of de pings met de 600 s-klok samenvallen (twee opeenvolgende buckets per ronde) en of ze verdwijnen met `upper_bound` 1232.
  Daarnaast stuurt de telefoon met het scherm uit gemiddeld 4 `Status` per 5 minuten (open punt b).
  Nagemeten door de Oppo-sessie: de 8 of 9 pings komen op een vaste klok van ongeveer 10 minuten, ook op wifi met MTU 1500 en ook na een
  nieuwe verbinding zonder dat het ritme verschuift. Dat past bij quinns 600 s-klok, maar een ronde is 30 tot 40 pakketten (11 KB) die
  dicht op elkaar zitten: een radiosessie per 10 minuten, dus het verklaart niet dat radio (93%) en CPU (96%) bijna altijd wakker zijn.
  Grotere verdachte, uit batterystats 18:05 tot 23:54: Tailscale zelf (31.954 pakketten verzonden op mobiel, radio 1 u 05 min, 46 sessies)
  tegen Tandem (4.699 verzonden, radio 5,5 min). Tailscale stuurt waarschijnlijk disco-heartbeats en netcheck zolang een peer in de laatste
  tientallen seconden verkeer had (nog te verifiëren), dus elk Tandem-pakket (ack, Pong, Status) kan het wakker houden. De winst zit dan in
  langere stiltes van Tandem op de tailnet: minder ack-uitlokkend verkeer, Status bundelen, MTU-ontdekking eenmalig. Meetplan voor Mark, onderweg,
  elk een uur met het scherm uit en zonder muziek: 1. Tandem actief, 2. Tandem gestopt met Tailscale aan, 3. Tailscale uit. Eerst meten, dan bouwen.
  Uitkomst van de nachtmeting (Oppo, 2026-11-20, mobiel, wifi uit, scherm uit, ProtonVPN uit, drie blokken van twee uur): Tandem en Tailscale
  zijn NIET de grote kostenpost. Alles aan 138 mA (Mac de hele tijd verbonden via de tailnet, 0 disconnects), Tandem gestopt 123 mA, ook
  Tailscale uit 131 mA; op wifi 69 mA. De Tandem-verbinding kost 's nachts dus ongeveer 15 mA, Tailscale zit in de ruis. De vloer op mobiel
  (rond 125 mA, CPU bijna altijd wakker, modem aan het ontvangen) komt van iets anders, hoofdverdachte Syncthing-Fork (draaide op batterij ondanks
  de run condition): geen Tandem-zaak, de Oppo-sessie zoekt het uit met Mark. De 221 mA van de avond kwam dus grotendeels niet door Tandem. R-V15
  deel 2 (0.3.28) is daarmee gelukt voor wat Tandem zelf kon; de MTU-ontdekking en het bundelen van `Status` blijven kleine verbeteringen.
  Dagtest 2026-11-20 (10:56 tot 13:56, na de Syncthing-fix, mobiel, Mark gebruikte de telefoon tussendoor, dus ruisig): alles aan 201 mA, Tandem
  gestopt met Tailscale aan 210 mA (Tailscale ongeveer 190 pakketten per minuut zonder Tandem-verkeer), Tailscale ook uit 126 mA met CPU 25%.
  Tandems eigen kosten zijn klein (nachts ongeveer 15 mA, overdag niet meetbaar); Tailscale houdt overdag de CPU wakker, maar die winst zag de
  nacht niet. De Oppo-sessie stelt Mark een tweede schone nachtmeting voor. Niets te bouwen voor Tandem tot die er is.
  Schone nachtmeting 2026-11-21 (02:47 tot 04:46, mobiel, niet aangeraakt, Tailscale aan, Tandem gestopt, Mac sliep, Syncthing uit): 80 mA, CPU
  24% wakker, radio 88% actief, Tailscale ongeveer 4.000 pakketten per uur (wifi: 69 mA). Overdag met een wakkere Mac en gebruik verstuurde
  Tailscale ongeveer 11.400 per uur. Het hoge verbruik van eerder (125 tot 221 mA) kwam vooral door Syncthing op Force start, plus app-activiteit
  na gebruik; Tailscale is geen grote kostenpost. De kosten van Tandem met een wakkere Mac zonder Syncthing zijn nog niet schoon gemeten
  (schatting ongeveer 15 mA bovenop de rust). Het MTU-punt en `Status` bundelen blijven kleine verbeteringen, alleen als Mark wil.
- **R-B31. Windows: elk ontvangen bestand krijgt het merk "van internet"** (keuze voor Mark). `T/zone.rs`: ook een Office-bestand
  van je eigen telefoon opent daardoor eerst in beveiligde weergave. Zo laten, of alleen programma's, scripts en snelkoppelingen.
  Keuze van Mark (2026-11-14): wat het beste werkt zonder gedoe voor de gebruiker. Dus alleen op wat iets kan starten (dezelfde
  soorten als `runs_something` in `T/browse.rs`); documenten openen gewoon. Gebouwd in PR 25.
- **R-V16. De telefoon als speaker haperen: het geluid stopt steeds kort en gaat dan weer verder** (gemeld door Mark op 2026-11-16; nog
  niet gebouwd, alleen genoteerd). Het geluid van de computer naar de telefoon (de Tandem Speaker, `docs/MUSIC_AND_SOUND.md`, de
  jitterbuffer van ongeveer 100 ms en de vertraging met drie standen: laag, normaal, soepel) loopt niet soepel. Eerst uitzoeken of het
  aan de stand ligt (laag laat bij een wisselende verbinding de buffer leeglopen) of aan de verbinding (wifi, Tailscale, mobiele data), en
  of andere apparaten dat ook hebben: een Mac of computer als luisteraar, de Xperia en de Oppo, het horloge, en de richting telefoon naar
  Mac (microfoon). Meet per apparaat hoe vaak de buffer leegloopt en hoeveel pakketten te laat komen (de logregel van de buffer bestaat
  al of komt erbij). Voorstel voor wat Mark wil: merkt het apparaat dat de buffer steeds leegloopt terwijl de stand laag staat, dan komt
  er een melding "Het geluid haperde, een andere stand kan beter" met een knop die direct naar de volgende stand (normaal, dan soepel)
  gaat, en dezelfde melding in alle vier de apps. Niets automatisch omzetten: de persoon kiest. Zekerheid: een vermoeden, pas te zien
  op een echt toestel.
  **Twee oorzaken in de code gevonden en verholpen in 0.3.45** (2026-11-29): de telefoon gooide na 150 ms zonder pakket ook weg wat nog
  in de buffer zat, en een nieuwe verbinding was te klein voor de pakketten van de oude. Daarnaast stopten Linux en Windows als afzender
  bij de eerste fout. De logregel staat nu elke minuut in logcat. Eerst opnieuw luisteren op 0.3.45; de melding met de andere stand pas
  als het daarna nog hapert.
- **R-V17. De tegels van Gezondheid mooier, met kleur en inzicht, op alle apparaten** (wens van Mark, 2026-11-16). De slaapscore beter in
  beeld (een duidelijke score met kleur, rood, oranje, groen, of een kleine meter naast de duur), bij Steps het rare cirkeltje weg en het
  stappendoel zichtbaar met een voortgangsbalk (stappen van het doel), en de hartslag met een kleur of meter. Rustig, geen gradient,
  dezelfde iconenfamilie als de rest. Het doel komt uit Health Connect of de horloge-app als dat er is, anders 10.000 als standaard. Op
  de Mac gevraagd aan de sessie van PR 31 (de tegels staan daar); Android, Linux en Windows volgen in een eigen ronde (alles op elk
  apparaat).
- **R-V18. Het horloge is binnen een dag leeg** (gemeld door Mark, 2026-11-18). Opdracht: uitzoeken wat het wakker houdt en zuiniger
  maken zonder dat meldingen, bellen, muziek, slaap, stappen of hartslag minder goed werken. Gebouwd in PR 49 (0.3.25). Per bron, in
  volgorde van wat het vermoedelijk kost (de kosten zijn uit de code en de sensorlogs afgeleid, niet in mA op een echt horloge gemeten):
  1. **Live hartslag** (`LiveHeart`): de hartslagsensor met de led staat doorlopend aan zolang iemand vraagt, elke sensorwaarde wekt de
     processor (`batchingPeriod` 0), en een Mac, Windows- of Linux-venster dat open blijft staan vraagt elke 30 s opnieuw, ook als het
     achter andere vensters zit. Dat kon de hele dag duren. Nu: de sensor schrijft per 2 s weg, de meting stopt na 15 minuten met daarna
     30 minuten rust (`LiveHeartLimit`), stopt bij uitzetten en als de link wegvalt, en de Mac en de Windows-app (ook Linux)
     vragen alleen terwijl hun venster zichtbaar is.
  2. **De telefoon stuurt het horloge dingen die niets nieuws zeggen** (`SendGate` in `WatchBridge`): een vernieuwde apparatenlijst elke
     minuut, een batterijbericht elke halve minuut, dezelfde spelerslijst bij elke callback, een melding die een app opnieuw plaatst (of
     met een voortgangsbalk elke seconde bijwerkt), en het weghalen van iets wat het horloge nooit kreeg. Elk bericht wekt de radio en de
     processor van het horloge, en elke melding kan ook nog trillen. Nu gaat een bericht alleen als het horloge er iets van weet te maken:
     zelfde toestand niet nog eens, een afspelend nummer dat op tijd is niet, een melding alleen bij andere woorden of na 2 minuten, een
     voortgangsbalk per 10 procent. Wat de wachtrij laat vallen mag opnieuw. De teller in het logboek (`adb logcat -s TandemWatch`, regel
     "Sent to the watch / left out") laat per soort zien wat er ging en wat er bleef.
  3. **Een hartslagmeting die niet eindigt** (`HeartTracker`): elke 5 minuten een meting van 30 s. Vond hij niets (horloge af, aan de
     lader), dan stond de opgeefgrens van 2 minuten alleen op papier: hij werd bij de volgende versnellingstik gecontroleerd, en die
     komen niet meer als het horloge af is, waarna de led bleef zoeken. Nu een eigen timer van 2 minuten (de sensor levert zijn blok na ongeveer 30 s, dus dat is ruim), en meteen stoppen als het horloge
     afgaat of aan de lader komt.
  4. **Een verbinding die steeds wegvalt** (`WatchBleClient`): elke keer opnieuw een scan van 60 s op volle sterkte en een terugval naar
     het begin na 30 s stabiel. Nu begint de snelle scan niet opnieuw binnen 10 minuten en telt een verbinding pas als stabiel na 2 minuten
     (`ScanPolicy`).
  Een keuze voor Mark: de grens van 15 minuten laat ook iemand die echt naar een zichtbaar Mac-venster kijkt na 15 minuten zonder getal
  zitten (30 minuten rust, de tegel valt terug op de gewone hartslag). Nu de computers niet meer vragen terwijl hun venster verborgen is,
  kan de grens ruimer (bijvoorbeeld 30 minuten aan, 15 uit) als dat prettiger is; de waarden staan in `LiveHeartLimit`.

  Niet veranderd, met de reden: de versnellingsmeter voor slaap (5 Hz in blokken van 4 minuten, een wekmoment per blok) en de stappenteller
  (5 minuten), omdat de slaapdetectie ze nodig heeft; de nachtopname zelf; de verbindingsprioriteit van Bluetooth (LOW_POWER zou de
  vertraging van meldingen en bediening verhogen, eerst op een echt horloge proberen). Health Services (passive monitoring) in plaats van
  eigen sensoren, waar het horloge de hartslag en de stappen zelf bundelt, kreeg Marks ja en staat hieronder (0.3.27).

  Gemeten, op een Android 35 emulator (telefoonvormig, geen Wear OS-image gedownload; geen diepe slaap, geen Bluetooth, geen sensorbuffer
  in de hardware, dus tellingen en tijden, geen mA): dezelfde test voor de oude en de nieuwe build, 4 minuten aan de lader, 6 minuten
  om de pols, 17 minuten een asker die elke 30 s blijft vragen (zoals een Mac-venster dat open blijft):
  - Live hartslag, registratie bij de sensorservice: oud `batchingPeriod` 0 us, nieuw 2.000.000 us (2 s).
  - Live hartslag, duur: oud 17 minuten en ononderbroken tot ik hem zelf stopte, nieuw gestopt na 15 minuten 02 s door de grens en daarna
    niet meer gestart ondanks de vragen. Over een dag met een open venster: een derde van de tijd (`LiveHeartLimitTest`) in plaats van de hele dag.
  - Hartslagmetingen van 5 minuten, wekalarm, jobs en wake locks: gelijk (6 metingen van rond de 26 s, `*walarm*:tandem:auto-sleep` een
    keer, geen jobs, in beide runs geen wake lock van de horloge-app zelf; alleen het bericht van het systeem bij de voorgrondmelding).
    Er is dus niets erbij gekomen.
  - De sensortijd in `dumpsys batterystats` is voor beide builds gelijk (ongeveer 41 minuten): de emulator laat het verschil in
    batching en de 15 minuten daar niet in zien, dus daar steunt niets op.
  - Berichten naar het horloge (`SendGateTest`, een rekenvoorbeeld van een uur met een apparatenlijst, een batterijbericht en een
    spelerslijst per minuut, een voortgangsbalk elke seconde 5 minuten lang en een herhaalde chatmelding): 544 aangeboden, 14 verstuurd.
    Het is een model van wat de telefoon deed, niet gemeten op een echte link: dat zegt de teller in het logboek na een dag.
  Gemeten op een echt horloge: niets. De meting die telt is de dag om de pols (zie `docs/TESTLIJST.md`, 0.3.25): het percentage 's avonds
  met en zonder deze build.

  **Health Services (0.3.27, Mark zei ja).** Stappen en hartslag van de dag komen van `PassiveMonitoringClient`
  (`androidx.health:health-services-client` 1.1.0, de enige nieuwe afhankelijkheid) in plaats van een eigen meting van 30 s per 5 minuten
  en een eigen stappenteller. Met de bibliotheek komen Guava (32.0.1-android), protobuf-lite en `concurrent-futures` mee, en de `fast`-build
  groeit met ongeveer 218 KB (5,63 naar 5,84 MB). Wat er veranderde (`PassiveHealth`, `PassiveHealthService`, `StepFeed`, `PassiveHeartRules`):
  - **Stappen**: `DataType.STEPS_DAILY` (het totaal sinds middernacht, in losse stukken aangeleverd, niet op volgorde: gesorteerd op
    `endDurationFromBoot`). `StepFeed` kiest de bron: Health Services zolang die levert, de eigen teller (die als schaduw meeloopt, ingesteld op
    5 minuten bundelen) als die 2 uur zwijgt terwijl de teller wel beweegt. De dag telt nooit twee keer (`DailySteps.count`, getest met een dagwissel
    en een verlaagd totaal).
  - **Hartslag**: `DataType.HEART_RATE_BPM`, per slot van 5 minuten de mediaan (`PassiveHeartRules.perSlot`), alleen betrouwbare waarden
    (accuracy laag of beter, net als de eigen meting). De eigen meting van 30 s slaat een tik over zolang er een verse waarde van het systeem
    is (jonger dan 20 minuten), en pakt het anders zelf op. Het horloge meldt de hartslagkromme hooguit elke 15 minuten en de stappen hooguit
    elke 5, zodat de winst van PR 49 niet verloren gaat.
  - **Terugval**: zonder Health Services op dit horloge, zonder toestemming, of als het systeem zwijgt, werkt alles als voor deze build. Elke
    30 minuten zonder levering registreert hij opnieuw (`reregisterIfDue`), want het systeem laat een registratie bij een herstart van zijn eigen
    dienst los.
  - **Toestemmingen**: stappen vragen `ACTIVITY_RECOGNITION` (er al), hartslag `BODY_SENSORS` tot en met Android 15 en `READ_HEART_RATE` vanaf Android 16,
    in de achtergrond `BODY_SENSORS_BACKGROUND` of `READ_HEALTH_DATA_IN_BACKGROUND` (de bestaande knop op de gezondheidspagina). Niets
    nieuws gevraagd: de samengevoegde manifesten van de build ervoor en deze hebben dezelfde 17 `uses-permission`. De bibliotheek voegt wel een
    `<queries>`-regel toe voor het systeempakket `com.google.android.wearable.healthservices` en een `VersionApiService`. Op Android 15 en
    ouder (dat pad is op de emulator, API 36, niet gelopen) staan stappen en hartslag in een registratie: weigert het systeem die om de
    hartslagtoestemming, dan valt ook de stappenbron terug op de eigen teller. Slechter dan voor deze build wordt het niet. Ontbreekt iets, dan staat dat in het logboek (`Wanted: ... Allowed: ...`) en meet Tandem zelf.
  - **Slaap: niet vervangen, met de reden.** Health Services biedt ook een slaapstand (`UserActivityState.USER_ACTIVITY_ASLEEP`, de emulator meldt dat
    hij die kent: `Passive: [...], sleep states: [USER_ACTIVITY_PASSIVE, USER_ACTIVITY_EXERCISE, USER_ACTIVITY_ASLEEP]`). De versnellingsmeter staat
    niet aan voor alleen die beslissing: `AutoSleep` en `SleepAutoDetector` rekenen ermee (25 minuten stil, wakker worden, `bedtime`-nachten en de
    ochtend), de nachtopname schrijft hem als ruwe data, en een slaapstand van het systeem zou vertraging en een eigen drempel meebrengen
    die ik op deze emulator niet kan beoordelen. Daarom is `AutoSleep` niet aangeraakt. Wat Mark zelf kan zien: dat de stand er op een Pixel Watch
    ook is (zelfde logregel), en dan is het een proef voor later, naast de huidige detector, niet erin.
  - **Live hartslag** (met `LiveHeartLimit`) blijft zoals hij was: die wil elke paar seconden een waarde, en dat geeft passive monitoring niet.

  Gemeten op een Wear OS 6 emulator (API 36, `whs.USE_SYNTHETIC_PROVIDERS` voor de nepgegevens van Health Services): de registratie en de
  capabilities in het logboek, levering elke minuut van 60 hartslagwaarden en 12 stapentotalen, de stappen van de app gelijk aan het totaal van Health
  Services na een schone start, een eigen meting die niet start zolang de waarde van het systeem vers is (`No measurement of our own: the system's newest value
  is 119 s old` tot `1021 s old`), en een eigen meting die wel start zonder toestemming voor hartslag, en stappen via de eigen teller zonder toestemming
  voor beweging. Niet gezien op de emulator: de eigen meting na 20 minuten van een stil geworden systeem (de nachtopname van de emulator begon
  halverwege en nam de tikken over; de regel is met `PassiveHeartRulesTest` getest) en het opnieuw registreren na een halfuur. Geen enkel
  batterijcijfer: een emulator kan de winst niet meten, en `PassiveHealth` belooft hem ook niet. De winst die ik verwacht is dat het horloge
  de hartslag en stappen toch al verzamelt voor zichzelf en wij dus geen tweede sensormeting en geen eigen teller meer wakker houden; dat zegt
  de dag om de pols.

  **Tweede ronde (0.3.32, Mark: "volgens mij nog niet zo zuinig").** Eerst een teller, zodat een dag om de pols zegt waar het blijft, en twee
  wijzigingen waarvan de winst uit de werking van Bluetooth volgt (de radio wordt minder vaak wakker), niet uit een meting.
  - **Het accu-logboek** (`PowerLog`, pagina Accu-logboek in de instellingen van het horloge): per klokuur de wekmomenten van Tandem zelf
    (sensorleveringen, Health Services, berichten van de telefoon, alarm, scherm aan), de tijd van de versnellingsmeter, de eigen hartslagmeting,
    de verbinding, het scannen en het scherm, de Bluetooth-brokken en het aantal berichten per soort, naast wat de accu verloor (procent en
    `BATTERY_PROPERTY_CHARGE_COUNTER` in mAh). Het kost niets: alles wordt in het geheugen opgeteld, zonder timer of wake lock, een uur sluit
    bij het eerste wat er daarna gebeurt, en er gaat een korte regel per uur (ruim onder een kilobyte) naar een bestand per dag, 14 dagen
    bewaard. Lezen kan op het horloge zelf of met `adb pull` van `/sdcard/Android/data/nl.markmaaktmedia.tandem.watch/files/power`
    (ook als `adb logcat -s TandemWatchPower`).
  - **Een telefoon die lang weg is** (`ScanPolicy.restMs`): na een halfuur zoeken wordt het 30 s zoeken per 150 s (een vijfde van de tijd) en
    bij scherm aan meteen even zoeken. Het horloge kan zonder koppeling niet via `autoConnect` wachten (het adres van de telefoon verandert
    en er is geen bonding), dus het scannen is wat er blijft; een telefoon die een nacht of dag weg is, is daar vermoedelijk de duurste vorm van (geschat, niet gemeten).
  - **De verbinding in rust** (`LinkPriorityRules`): staat het horloge stil (scherm uit, geen verkeer, 30 s na het verbinden)
    dan vraagt het om `CONNECTION_PRIORITY_LOW_POWER` (een verbindingsmoment per ongeveer 100 tot 125 ms in plaats van 30 tot 50 ms). Een
    stoot berichten (4 brokken binnen 2 s) of het scherm aan zet hem terug op de gewone stand (30 tot 50 ms), en de snelle stand blijft voor
    wat die al had (de aanwijzer). Valt de verbinding drie keer in een uur weg terwijl hij op zuinig stond, dan blijft hij 12 uur op gewoon. Een melding komt dus hooguit een verbindingsmoment later bij
    een horloge in rust, en het scherm aan merkt niets.
  - **Gezocht en niet veranderd, met de reden.** De versnellingsmeter (5 Hz, blok van 4 minuten, een wekmoment per blok) blijft ook overdag:
    de detectie van dutjes en de start en het einde van de nacht rekenen ermee (`MAX_GAP_MS` 12 minuten tussen waarden), en een lagere
    frequentie of grotere blokken zouden een dutje missen. De nachtopname loopt alleen als de gebruiker hem aanzet. Tiles, complications en
    een eigen always-on scherm bestaan in de horloge-app niet, dus daar vernieuwt niets te vaak. De eigen hartslagmeting en stappenteller
    staan sinds 0.3.27 alleen nog als vangnet naast Health Services.
  - **Gemeten (Wear OS 6 emulator, API 36)**: de teller schrijft na een uurwissel een regel (216 bytes met een uurtje van 9 wekmomenten), de
    pagina leest hem terug en laat er de lopende periode naast zien, scherm aan en uit telt als wekmoment en schermtijd, en niets crasht. Niet gemeten:
    de emulator heeft geen Bluetooth, dus het zoeken in rust en de prioriteit zijn alleen met eenheidstests bewezen (`ScanRestTest`, `LinkPriorityTest`);
    de accu van de emulator is nep (aan de lader, vaste teller); geen enkele mA. Wat de twee wijzigingen opleveren zegt pas de dag om
    de pols: kijk in het logboek naar de wekmomenten per uur en naar "verbinding zuinig" en vergelijk het percentage 's avonds met 0.3.30.
- **R-V19. Een nieuwe telefoon, of een andere hotspot: de Mac moet het weten** (vraag van Mark, 2026-11-18: "wat gebeurt er als je een nieuwe
  telefoon hebt? dan weet de mac niet dat je nieuwe hotspot hebt"). Nagelezen op main 52bbf7bd: ja, het ging fout. De Mac bewaarde een
  naam (`hotspotSSID`) en een wachtwoord (`hotspot.secret`) voor alle telefoons, en `joinAndConnect` verbond daarmee. Een nieuwe telefoon,
  of een andere naam of een ander wachtwoord, gaf na tien pogingen van vier seconden "The hotspot is not visible yet", zonder te zeggen wat
  er te doen viel. En de telefoon zei zijn hotspotnaam nooit: `HotspotMsg::State { ssid }` bestaat, maar Android stuurde `ssid = null`, en
  over Bluetooth (de weg als de Mac geen netwerk heeft) past er alleen een status en een aantal in. Gebouwd in 0.3.26:
  1. **Per telefoon** (`HotspotProfiles`): naam en wachtwoord horen bij het apparaat. Wat er al stond gaat naar de eerste Android-telefoon
     die de Mac kent (die werd altijd gevraagd), niemand vult iets opnieuw in. De Mac vraagt aan een telefoon die in bereik is en zijn
     hotspot ingevuld heeft; de lijsten van netwerken die de Mac niet als "eigen" ziet bevatten alle hotspotnamen.
  2. **Melding, een keer per naam** (`HotspotRules`, getest zonder app): "Hotspot van <telefoon> is nieuw" als systeemmelding en als rij in het
     menubalkpaneel (Later of Instellen). De knop opent de pagina van die telefoon met het instelscherm en de naam al ingevuld. Twee bronnen:
     de telefoon zegt zijn naam (nieuw bericht `HotspotMsg::Name`, en `ssid` in een `State`; alleen met Shizuku), of verbinden mislukt omdat de
     naam niet te vinden is of het wachtwoord geweigerd wordt (werkt voor elke telefoon en over Bluetooth). Geen blijvende waarschuwing.
  3. **Wachtwoord van de telefoon halen** (Shizuku): de shell heeft NETWORK_SETTINGS en leest `getSoftApConfiguration` zoals `ShellWifi` de
     opgeslagen netwerken leest. Het instelscherm heeft "Wachtwoord ophalen bij <telefoon>": een `Ask` over de bestaande Wi-Fi-deelroute, de
     telefoon antwoordt met `Share`, de Mac slaat het op bij die telefoon. Geen nieuwe rechten of afhankelijkheden. Gezien dat de shell het
     leest: op een Android 16 emulator (naam, beveiliging en wachtwoord uit `getSoftApConfiguration` als `shell`). Niet gezien: de hele
     route met Shizuku op een echte telefoon, en dat de Android 17 van de Xperia dezelfde aanroep nog toestaat.
  4. **Linux en Windows**: hebben het hotspotverzoek zelf niet (zie `docs/PARITY.md`), dus er is niets om te onthouden of te melden. Het
     komt mee als het verzoek er is; het bericht `HotspotMsg::Name` en de beslissingen in `HotspotRules` zijn er dan al. Niet gebouwd.
  Open: een telefoon zonder Shizuku zegt zijn naam niet en kan geen wachtwoord geven (geen app mag zijn eigen hotspot lezen), dus daar
  blijft het de fout bij het verbinden en intikken. Zit er een nieuwe telefoon naast de oude in de kring, dan kiest de Mac er een die in
  bereik is; een apart keuzemenu voor welke telefoon de hotspot levert is er niet.
- **R-V20. Een andere VPN met kill switch blokkeert de tailnet-route, en de app zegt er niets over** (gemeten 2026-11-19, Oppo-sessie, 0.3.28:
  geen regressie). ProtonVPN draaide op de Mac naast Tailscale (allebei Connected, Proton met de default route op utun6). Een UDP-pakket van
  de telefoon kwam op de Mac aan, maar de Mac kon niet antwoorden (`Network is unreachable`), `tailscale ping` werkte wel (dat loopt via
  tailscaled zelf). Elke Tandem-dial over de tailnet mislukte in beide richtingen tot Proton uit ging; daarna verbond de Mac in een dial,
  route tailnet. Wens: zie je dat een tailnet-adres al vaker mislukte terwijl de ander wel bereikbaar is via een andere weg, of dat een
  tweede VPN actief is, zeg dan bij het apparaat in een zin wat er speelt ("Een andere VPN kan Tailscale blokkeren"), alleen als je erop
  klikt of het apparaat opent, geen blijvende waarschuwing. Nog niet ontworpen. Bijvangst: de Mac logde die verbinding als route tailnet
  (dialer), de telefoon als route `other` (dialer=false): dezelfde verbinding krijgt aan de ontvangende kant een ander label. Nog niet
  uitgezocht waarom (welk adres de telefoon als afzender ziet); het raakt alleen het log en de routekeuze op de telefoon.
- **R-V21. Mac: "Dit apparaat verwijderen" naar de instellingen van het apparaat** (gevraagd door Mark, 2026-12-03; gedaan in 0.3.49). Nu staat het als
  eigen kaart onderaan de apparaatpagina, onder de bestanden (`M/UI/DeviceDetail.swift:494`). Het hoort op de pagina "Instellingen
  voor dit apparaat" (`:480`), als laatste regel, met dezelfde bevestiging als nu. Android heeft het daar al
  (`A/ui/screens/DeviceSettingsScreen.kt:115`); op Linux en Windows staat het al in het blok met de instellingen van het apparaat
  (`windows/ui/js/pages.js:605`).
- **R-V14. Linux en Windows: `T/pointer_ready.rs` vraagt bij elke tik of het scherm vergrendeld is** (klein). Het leest
  `lid::locked()` in zijn eigen lus, terwijl `T/lid.rs` dat sinds PR 11 van logind hoort. Voorstel: de stand van `lid.rs` gebruiken.
- **R-D20. Linux en Windows: het paneel bij het systeemvak is weg zodra je erheen sleept** (klein). Het paneel sluit als het de
  focus verliest, dus een bestand uit de bestandsbeheerder kan er alleen op als het al open staat. Voorstel: het paneel openen
  terwijl een sleep boven het pictogram hangt.
- **R-B33. De vrije ruimte van P5 is die van de systeemschijf** (klein). De Mac meldt de ruimte van `/` (`M/Model/EngineModel.swift`,
  `pushStatus`), Android die van de interne opslag. Staat de downloadmap op een andere schijf, dan weigert de ontvanger te vroeg of
  te laat. Voorstel: de ruimte van de schijf van de downloadmap melden.
- **R-B34. `tandemd` met een lange `--data-dir` start stil een tweede engine** (klein, vooral bij testen). Is het pad langer dan 104
  tekens, dan kan de besturingssocket niet gemaakt worden en zegt `tandemd run` niets; `tandemd send` start daarna een tweede engine
  met dezelfde identiteit en de verbindingen vallen steeds weg. Voorstel: de fout tonen en stoppen.
- **R-B35. De maat van een ander scherm wordt niet onthouden** (zeker, gemeld door Mark 2026-11-14). De pagina met de opstelling van
  de gedeelde muis toont "Size not known yet" voor elk apparaat dat zijn maat in deze run nog niet heeft gezegd, ook als het die
  eerder wel zei. Mac: `M/Platform/PointerShare.swift` houdt `sizes` alleen in het geheugen (`M/UI/ArrangementEditor.swift:101`
  toont de tekst). Linux en Windows: `T/arrange.rs` (`SIZES`, `learned`) doet hetzelfde. Gevolg: na een herstart, of zolang een
  apparaat weg is, staat het scherm er op een gegokte maat en ligt de rand verkeerd. Voorstel: de laatst gehoorde maat per apparaat
  opslaan bij de opstelling, bij de start inlezen, en weghalen als het apparaat uit de circle gaat.
- **R-B36. Tests van de kern falen af en toe op de runners van CI** (zeker, kost elke keer een herstart van CI). Gezien op
  2026-11-14, steeds los van de wijziging: `a_second_screen_that_is_turned_is_resized_within_its_session`,
  `a_press_carries_its_position_over_the_stream` (`tests/live_touch.rs:118`) en
  `a_device_that_was_killed_gets_back_in_before_the_old_connection_times_out` (`tests/mesh.rs:629`). Alle drie hangen aan een
  vaste wachttijd. Op 2026-11-15 kwamen er twee bij: `a_new_bluetooth_link_carries_the_network_and_a_phone_never_announces`
  (`tests/wifi.rs`, op de macOS-runner) en `sound_travels_as_datagrams_and_arrives_in_order` (`tests/mesh.rs`, op de
  Windows-runner). Voorstel: wachten op de gebeurtenis in plaats van op de klok, of de marges ruimer in CI.
- **R-B37. Een code uit een sms komt niet vanzelf op de computer** (gemeld door Mark 2026-11-14, oorzaak nog niet gezien op een
  toestel). De weg: `A/messages/SmsBridge.kt` (`look`, `sendCodes`) leest het bericht zelf, `A/mirror/MirrorListener.kt` de melding,
  `A/messages/CodeDelivery.kt` stuurt de code, en de Mac kopieert hem in `M/Model/EngineModel.swift` (`.notification`, `copyCodes`).
  Waar het kan stranden, in volgorde van kans: (1) sinds Android 15 haalt Android de tekst uit een melding met een code, en houdt het
  berichten met een hash of een webadres en RCS drie uur achter voor andere apps; dan werkt het alleen met de toestemming die
  Shizuku zet (`A/messages/CodeGrant.kt`), en die volgt de schakelaar alleen als Shizuku op dat moment klaar staat. (2) Zonder
  toestemming om sms te lezen (`SmsAccess.canRead`) doet de weg via het bericht niets. (3) `sendCodes` stopt als de sms-app is
  uitgezonderd bij het spiegelen (`prefs.mirrors`), ook als iemand dat deed om dubbele meldingen te voorkomen. (4) De herkenning
  in `K/otp.rs` mist de tekst. Voorstel: eerst namaken op een emulator met Android 15 en 16 (`adb emu sms send`), met gewone codes,
  codes met een hash, Nederlandse teksten, en de sms-app uitgezonderd; dan per oorzaak oplossen, de sms-app niet laten meetellen
  voor codes, en uitzoeken of een koppeling als begeleidende app (CompanionDeviceManager) de toestemming zonder Shizuku geeft. De rij
  Codes in de instellingen zegt al wanneer de telefoon geen codes kan zien; nakijken of dat op het juiste moment gebeurt.
  Stand (PR 26): drie oorzaken gevonden op emulators (Android 15 en 16) en opgelost: de sms-app uitgezonderd bij Apps, "Meldingen
  naar je apparaten sturen" uit, en de eerste sms vlak na een herstart van de app. Codes hebben nu een eigen weg (`code_only` in
  `NotificationMsg`): de computer kopieert de code en toont de melding niet. Niet op te lossen zonder Shizuku: een code in een
  chatbericht (RCS) en berichten die Android achterhoudt; de rij Codes zegt dat nu. CompanionDeviceManager is uitgezocht en kan
  niet: het profiel voor een computer is alleen voor systeem-apps. Nog open: een oudere Mac of pc die `code_only` niet kent toont de
  melding van een uitgezonderde app toch, en op een echte telefoon is het nog niet gezien.
  **Weer open (gemeld door Mark, 2026-12-27; 0.3.62 was toen de nieuwste):** de code uit een sms komt in het echt nog steeds niet
  vanzelf op zijn andere apparaten. Oorzaak onbekend. Later nagaan, niet nu. Eerst uitzoeken: welke telefoon, welke versie van
  Tandem op elk apparaat, welke berichten-app, sms of chatbericht (RCS), en wat de rij Codes in de instellingen zegt. Daarna de
  weg van de code op die telefoon volgen, van het bericht tot het klembord van elk ander apparaat, zonder de code zelf in een log
  te zetten.
  Stand (0.3.63): een vierde oorzaak gevonden en opgelost. `SmsBridge` brak een lezing af zodra de berichten opnieuw veranderden,
  terwijl het bericht al als gezien telde; op een telefoon met veel berichten ging de code dan verloren. Andere Android-telefoons
  kregen nooit een code en krijgen hem nu wel. De rij Codes zegt wat er met de laatste code gebeurde. Open tot Mark het op zijn
  eigen telefoon ziet werken.
- **R-V13. De redenen van de kern zijn Engelse zinnen, in elke taal** (zeker, klein tot middel). Een overdracht die mislukt toont
  de tekst van de kern zoals hij is, bijvoorbeeld "The connection dropped" in een Nederlandse app (gezien in de proefversie van de
  Linux- en Windows-app, 2026-11-14). Alleen "cancelled", "declined" en "expired" zijn vertaald. Voorstel: de kern geeft een vaste
  code per reden (verbinding weg, controlesom, geen ruimte, bestand weg) en de apps vertalen die.
- **R-T:** de proef van R-B1 is gedaan op de Oppo (2026-11-14): voor de fix stuurde een deelverzoek van buiten zonder tik, erna
  niet meer. Wat Mark zelf nog moet zien staat in `docs/TESTLIJST.md`, die bij elke samengevoegde PR wordt bijgewerkt.

### R-P. Gekozen door Mark (2026-11-14), en hoe het gebouwd wordt

Mark koos negen functies: de wachtrij, neerzetten met een plaatshouder, de telefoon bij slepen, echte mappen, hervatten na een
herstart, vertrouwen per apparaat met een pagina Circle, vrije ruimte vooraf, een paneel Onderweg en Inkomend, en sturen tussen
twee andere apparaten. Niet nu: de plank aan de schermrand (R-I7). Geschrapt: de gedeelde klembordgeschiedenis (R-I10). Komt er
nooit: een pagina Regels (R-I30). De bugs (R-B) en de rest zijn nog niet gekozen.

Werkwijze, zodat een lichter model het meeste kan bouwen zonder dat de kwaliteit zakt:

1. **Het contract, door een sterk model**: het bericht in `proto.rs`, de logica en de tests in de kern, de functies in `ffi.rs`,
   en per pakket een korte lijst "klaar als". Hier zit wat moeilijk is: UniFFI, async, en oude versies die moeten blijven werken.
2. **De Mac als voorbeeld, door hetzelfde model**: een schil helemaal af, zodat de andere drie iets hebben om na te doen.
3. **De andere schillen, door een lichter model** (Sonnet, of de lokale AI met `/lokaal`): Android, dan Linux en Windows, een
   apparaat per taak, met als opdracht "doe na wat de Mac doet" en een test die vanzelf slaagt of faalt (bouwen, de kerntest,
   `mock.js`).
4. **Controle door het sterke model**: de diff lezen, zelf bouwen, de lijst "klaar als" nalopen. Daarna pas een echt toestel.

Regels: kernpakketten na elkaar (ze raken allemaal `proto.rs`, `ffi.rs` en `transfer.rs`), schillen mogen naast elkaar. Geen
pakket zonder test. Een licht model zegt niet zelf dat iets af is. Goed opwarmwerk voor het lichte model, elk een bestand met een
duidelijke oplossing: R-B4, R-B5, R-B7, R-B8, R-B17, R-B20, R-D1, R-D2. Eerst doen, want de pakketten bouwen erop: R-B8, R-V6, R-V7.

Aansturing (afgesproken met Mark, 2026-11-14): een sessie stuurt, en start per ronde hooguit drie bouwsessies die elkaars
bestanden niet raken, elk vers gestart, in een eigen werkmap (`.claude/worktrees/` in de repo, vanaf de nieuwste main) en met een
eigen PR. Kern en ontwerp op Opus (high), schillen en kleine fixes op Sonnet (medium). De sturende sessie leest elke PR na, voegt
hem samen als de CI groen is (rebase), werkt daarna dit bestand en `docs/TESTLIJST.md` bij, en start dan vanzelf de volgende ronde.
Meer sessies tegelijk maakt het niet sneller af: de limiet van het abonnement is de rem, niet het aantal sessies.

Wat elke bouwsessie meekrijgt: `AGENTS.md` en `CLAUDE.md` lezen en volgen; nooit in `/Users/mark/Documents/Apps/Tandem` zelf
werken; `docs/ROADMAP.md`, `docs/TESTLIJST.md` en `changelog.json` niet aanraken; de PR eindigt met "Te testen door Mark"; alleen
de debug-app op de Oppo (`3B164V0127K00000`), die gedeeld wordt, dus liever een eigen emulator; nooit de Xperia; eerlijk zeggen
wat een test bewijst, wat gezien is en wat alleen gecompileerd is.

De echte Tandem blijft met rust (eis van Mark, 2026-11-14): de app in `/Applications`, zijn gegevens in
`~/Library/Application Support/Tandem` en de gewone app op de telefoons worden nooit gestopt, herstart, gewist of vervangen. Testen
gaat met de Dev-app in een eigen datamap, de debug-app of een eigen emulator, in een eigen testcircle. Na het testen ruimt de
sessie op en kijkt het na: Dev-app en `tandemd` gestopt, hun datamappen weg, de debug-app van de telefoon af, emulators uit en
verwijderd, en de echte app draait nog.

Rondes:

- **Ronde 1 (klaar, PR 4 tot 8):** de zekere bugs, beveiliging, het delen op Android, en P1.
- **Ronde 2 (gestart 2026-11-14):** (a) kern en Mac: eerst een gewone overdracht op main controleren, dan R-V12, P2 en P5 met de
  Mac als voorbeeld; (b) Android: R-B19, R-B21, R-B25, R-B28, R-B32, R-V1, R-V3, R-V4; (c) Linux en Windows: R-B10, R-B18, R-B24,
  R-B29, R-D11, R-V5. Los daarvan: de updatebanner die de navigatiebalk verschuift.
  Stand: alles is samengevoegd (PR 10 tot 15).
- **Ronde 3 (klaar, PR 17 tot 25):** (a) kern en Mac: P3 en P3b, en R-V13 (vaste codes voor redenen); (b) Android en Linux en
  Windows: de schillen van P2 en P5 naar het voorbeeld van de Mac, zoals `docs/TRANSFERS.md` het beschrijft; (c) Mac: R-B11,
  R-B16, R-B23, R-B26 en het slepen vanaf en naar de Mac (R-D5 tot R-D8, R-D12, R-D13, R-D16, R-D17, R-D18).
  Erbij gekomen: R-B35 (de maat van een ander scherm onthouden), de Mac in (c), Linux en Windows in (b).
- **Ronde 4 ((b) klaar in 0.3.20, PR 27, 28 en 30; (a) en (c) gestart 2026-11-15):** (a) kern en Mac: P4 en P9, en de kleine kernpunten R-B12, R-B13 en de rest van R-B27;
  (b) Android en Linux en Windows: de schillen van P3 en P3b, en op Android slepen in en uit de app (R-D4 a en b); (c) P6: de
  poort in de kern en een proef van de pagina Circle in `mock.js`, waarna Mark kiest.
- **Ronde 5 (wacht op Mark):** P7 en de rest van P8, de schillen van P4 en P9, en de sleeppunten voor Linux en Windows (R-D10,
  R-D14, R-D15). Alleen te beoordelen op echte computers: vraagt toegang tot de Linux-laptop en een Windows-pc. Ook wachtend op
  een keuze van Mark: het ontwerp van de pagina Circle.

Pakketten, in deze volgorde:

- **P1. Een overdrachtsboek in de kern** (**gebouwd, PR 6**; sterk model; basis voor P2, P3 en P4). Aanbiedingen, in en uit, bewaard in de datamap:
  wat, voor wie, hoe ver. Nu staan ze alleen in het geheugen (`K/engine.rs:117`). Klaar als: een kerntest een overdracht
  halverwege stopt, de engine opnieuw start en het boek de stand teruggeeft.
- **P2. Hervatten na een herstart** (R-I5). Eis van Mark: nooit vanzelf doorgaan. Na de start meldt de kern per halve overdracht
  dat hij er is; de app vraagt "Verder gaan of weggooien?". Pas na ja wordt de rest opgehaald; nee gooit het deelbestand weg en
  zegt het de afzender. Vraagt een bericht "dit aanbod opnieuw", want de afzender moet het bestand nog hebben. Klaar als: de
  kerntest het ja-pad, het nee-pad en "de afzender heeft het niet meer" dekt.
- **P3. Wachtrij voor apparaten die weg zijn** (R-I4). `send_files` zet ontvangers die offline zijn in het boek; bij `Connected`
  gaat het aanbod uit. Te zien bij Gedeeld als "wacht op <apparaat>", met een kruisje. Grenzen: vervalt na 7 dagen; is het bestand
  weg of veranderd, dan melden en niet sturen. Android: een bestand van een andere app eerst naar `outgoing/` kopieren, want de
  toestemming verloopt.
- **P3b. Een paneel Onderweg en Inkomend** (R-I21, gekozen 2026-11-14). Een plek voor alles wat loopt, binnenkomt, op een ja
  wacht, in de wachtrij staat of mislukt is, met Opnieuw en Stop, en bij een halve overdracht Verder gaan of Weggooien. Leest het
  overdrachtsboek van P1, dus na P2 en P3. Op alle vier de apps, de Mac eerst als voorbeeld.
- **P4. Echte mappen** (R-I2). `ShareItem` krijgt een relatief pad (`#[serde(default)]`), de ontvanger maakt de mappen, en een
  oude versie krijgt de zip zoals nu (nieuwe cap). Elk deel van het pad door de naamcontrole (R-V6). Klaar als: een kerntest met
  drie lagen, een lege map en een naam die naar buiten wil.
- **P5. Vrije ruimte vooraf** (R-V9; klein, een goed eerste pakket voor het lichte model). De afzender waarschuwt als het aanbod
  groter is dan de vrije opslag die de ontvanger meldt. De ontvanger weigert met de reden "geen ruimte" voor het ophalen begint.
- **P6. Vertrouwen per apparaat en een pagina Circle** (R-I6). Kern: per apparaat een niveau (eigen, beperkt, alleen sturen) en een
  poort `allowed(peer, action)` in `K/session.rs` voor elke gevoelige gebeurtenis: bestanden wissen, ontgrendelen, vergrendelen,
  bedienen, wifi-wachtwoord, bellen, meldingen, klembord, herstarten. In de kern, zodat alle vier de apps het vanzelf hebben. Elk
  apparaat meldt zijn tabel in de status, zodat elk apparaat het hele web kan tekenen. De pagina: de apparaten in een kring met
  lijnen ertussen, een kleur per soort recht; tik op een apparaat en het komt in het midden, met een spaak naar elk ander apparaat
  en de schakelaars erop. Wat een ander apparaat toestaat verander je daar ("Open op <apparaat>" bestaat al). Eerst een ontwerp
  door het sterke model, met een proef in `mock.js`, en Mark kiest.
- **P7. Neerzetten met een plaatshouder** (R-I1, groot). Mac eerst (`NSFilePromiseProvider`), dan Windows, dan Linux. Alleen op
  echte computers te beoordelen; niet voor een licht model.
- **P8. De telefoon doet mee met slepen** (R-I3, R-D4). Stap (a) en (b) zijn afgebakend en geschikt voor het lichte model; stap
  (c), het kaartje bij de aanwijzer, na P7. Zie ook R-I16.
- **P9. Sturen tussen twee andere apparaten** (R-I22, gekozen 2026-11-14). Vanaf apparaat A zeg je tegen B: stuur dit naar C.
  Kern: een bericht van A naar B met de paden (uit de mappen die B aan A toont) en het doel. B controleert dat A die bestanden mag
  lezen (`FilePolicy`) en dat C in de circle zit, en stuurt ze dan zelf naar C als gewoon aanbod, met "op verzoek van A" erbij. C
  beslist zoals altijd voor B. B geeft de voortgang door aan A. In de apps: bij Bestanden van een ander apparaat een knop "Stuur
  naar" met de andere apparaten. Na P6, zodat de poort van het vertrouwen er is; het paneel (P3b) toont hem.

### R-B. Bugs en beveiliging

Ernstig:

- **R-B1. Android: elke app op de telefoon kan Tandem zonder tik laten sturen** (zeker). `A/share/ShareTargetActivity.kt:81`
  vertrouwt `EXTRA_SHORTCUT_ID` van elke app (ook "all") en stuurt meteen (`:113`). `A/engine/EngineHost.kt:440` opent daarbij
  elk adres, ook `file://` naar de eigen map van Tandem (de ssh-sleutel van de telefoon, `A/ssh/SshSession.kt:128`). Tekst die
  met http begint gaat mee als "openen" (`:142`) en opent vanzelf in de browser van elke computer (`M/Model/EngineModel.swift:553`).
  Merk je: tabbladen die vanzelf opengaan, of bestanden op je computers die je nooit stuurde. Voorstel: `file` en de eigen
  providers weigeren, de snelkoppeling alleen volgen als het deelmenu van Android het venster startte, en gedeelde tekst nooit
  met "openen" sturen zonder tik.
- **R-B2. Een apparaatnaam breekt "Sturen naar", en kan opdrachten uitvoeren** (zeker dat het breekt, misbruik waarschijnlijk).
  Windows `T/sendwith.rs:396`: alleen de rechte apostrof wordt verdubbeld, maar PowerShell leest de gekrulde ook als aanhalingsteken,
  en macOS noemt een Mac standaard "Mark’s MacBook Pro". Het script mislukt dan en er komt voor geen enkel apparaat een
  snelkoppeling. Linux `T/sendwith.rs:314` en `:323`: de naam gaat rauw in het bestand van Dolphin en Nemo; een naam met een
  regeleinde krijgt zo een eigen `Exec`. Voorstel: de snelkoppeling in Rust maken (IShellLinkW), en namen een keer schoonmaken in
  de kern (R-V6).
- **R-B3. Ontvangen bestanden krijgen geen quarantainemerk** (zeker dat het ontbreekt). Nergens wordt `com.apple.quarantine`
  (Mac) of `Zone.Identifier` (Windows) gezet. `M/Model/FilesBrowser.swift:244` haalt een bestand van een ander apparaat op en
  opent het meteen; `T/commands.rs:648` en `T/desktopsearch.rs:638` ook. Een `foto.command` of `.lnk` start zo zonder de vraag
  van Gatekeeper of SmartScreen. Voorstel: het merk zetten op alles wat binnenkomt, en eerst vragen bij uitvoerbare soorten.
- **R-B4. Android 12 en 12L: crash bij de eerste melding die gespiegeld wordt** (zeker). `A/mirror/MirrorListener.kt:142`, `:155`,
  `:201`, `:261` gebruiken `getParcelable(naam, klasse)`, dat pas vanaf Android 13 bestaat; `minSdk` is 31 en lint breekt de bouw
  niet af (`android/app/build.gradle.kts:102`). Voorstel: `BundleCompat.getParcelable`, en R-V8.
- **R-B5. Mac: de knoppen in het Controlecentrum doen niets** (zeker). `M/Platform/ControlBridge.swift:50`: `current()` zet de
  sleutel niet in `control-state.json`, de extensie stuurt dus geen sleutel mee (`macos/ControlExtension/Controls.swift:33`) en
  `perform` stopt op regel 74. Voorstel: `key: key` meegeven. Bevestigd op de echte Mac (2026-11-14): `control-state.json` van
  de draaiende app (0.3.15) heeft geen `key`.
- **R-B6. Android: een bestand naar twee apparaten tegelijk mislukt** (zeker). `A/engine/AndroidFiles.kt:28`: elke lezer krijgt een
  kopie van dezelfde descriptor, en kopieen delen een leespositie; de `lseek(0)` van de een zet de ander terug. De controlesom
  klopt niet, het wordt opnieuw geprobeerd en mislukt weer. Voorstel: in de kern op positie lezen (R-V7).
- **R-B7. Android: meer dan 48 bestanden delen verliest er een paar** (zeker). `A/engine/AndroidFiles.kt:75`: bij 48 wordt een
  willekeurige descriptor gesloten, ook van een bestand dat nog niet is opgehaald. `release()` wordt nergens aangeroepen, dus de
  rest blijft voor altijd open. Voorstel: volgorde van binnenkomst, een hogere grens, en sluiten als het laatste apparaat klaar is.
- **R-B8. Stoppen naar een apparaat stopt het sturen naar alle apparaten** (zeker). `K/transfer.rs:134`: `cancel_transfer` zet het
  stopteken van het hele aanbod (`on_share_cancel` op regel 146 doet het wel goed). Voorstel: alleen stoppen als er geen
  ontvangers meer zijn.

Middel:

- **R-B9. Een naam uit de bestandenlijst van een ander apparaat kan buiten de map schrijven** (waarschijnlijk).
  `M/Model/FilesBrowser.swift:240`, `:254`, `:270` en `T/browse.rs:90` plakken de naam zo aan de doelmap; `K/files.rs` controleert
  alleen aan de kant die bedient. Vraagt een apparaat in de circle dat liegt. Voorstel: namen met `/`, `\`, `..` of een schijfletter
  weigeren en na het samenstellen controleren dat het doel in de map ligt.
- **R-B10. Updater op Linux en Windows: de download staat op een voorspelbare plek** (waarschijnlijk, alleen met een tweede
  gebruiker op de pc). `T/update.rs:341`: `/tmp/Tandem-update`. De controle gebeurt in het geheugen, daarna wordt het bestand
  opnieuw van dat pad gekopieerd (`:325`). Voorstel: een eigen map met rechten 0700 en de gecontroleerde bytes zelf wegschrijven.
- **R-B11. Updater op de Mac** (zeker in de code). `M/Platform/Updater.swift:239`: ontbreekt de sleutel of is hij geen base64, dan
  wordt de handtekening overgeslagen in plaats van geweigerd. Geen controle dat de uitgepakte versie bij de tag hoort (een oude,
  getekende build kan als nieuw worden aangeboden). `:102`: `check()` let niet op een lopende download, dus weer actief worden na
  een minuut start een tweede. `:230` en `:280` draaien op de hoofddraad. Voorstel: dicht falen, versie vergelijken, vroeg stoppen
  tijdens downloaden, en het uitpakken van de hoofddraad af.
- **R-B12. Hervatten bij Bestanden kan stil een kapot bestand opleveren** (zeker). `K/files.rs:888`: het plakt verder aan
  `<naam>.tandem-part` zonder te kijken of de bron nog dezelfde is, en zonder controlesom. Voorstel: grootte en `modified_ms` van
  de eerste poging bewaren, bij verschil opnieuw beginnen, aan het eind de lengte controleren.
- **R-B13. Quick Share laat halve bestanden staan en begrenst niets** (zeker). `K/quickshare/transfer.rs:261`: bestanden krijgen
  meteen hun echte naam en worden bij een fout of annuleren niet weggehaald. `:273`: er wordt niet gekeken of er meer binnenkomt
  dan aangekondigd. `K/quickshare/service.rs:248`: onbeperkt verbindingen tegelijk, zonder tijdslimiet op de begroeting. Voorstel:
  als `.part` schrijven en aan het eind hernoemen, stoppen boven de aangekondigde grootte, hooguit 8 tegelijk en 15 seconden.
- **R-B14. Een geweigerd aanbod: de afzender hoort niets** (zeker). `K/session.rs:443`: geen gebeurtenis. Het bestand blijft op
  wachten staan tot het na 6 uur stil verdwijnt (`K/engine.rs:1237`). Voorstel: per bestand een `Finished` met "geweigerd", ook
  als een aanbod verloopt.
- **R-B15. Android: delen van veel bestanden of bestanden uit de cloud bevriest de app** (zeker dat het op de hoofddraad draait).
  `A/engine/EngineHost.kt:413` en `:440`: `describe` opent elk bestand op de hoofddraad; bij Google Foto's haalt dat het bestand
  eerst op. Voorstel: `withContext(Dispatchers.IO)`.
- **R-B16. Mac: een map sturen bevriest het venster** (zeker). `M/Model/EngineModel.swift:1224` zipt op de hoofddraad
  (`M/Platform/Files.swift:95`), de tijdelijke zip wordt nooit weggehaald, en `outgoingSources` (`:1226`) is op naam: twee
  bestanden met dezelfde naam wijzen naar de verkeerde bron. Voorstel: zippen buiten de hoofddraad, opruimen na `Finished`,
  sleutel op aanbod en nummer.
- **R-B17. Android: het deelvenster** (`A/share/ShareTargetActivity.kt`). Stuurt dubbel of breekt af bij draaien of vouwen tijdens
  het wachten (`:113`, waarschijnlijk). Tekst met opmaak wordt geweigerd met "niets om te delen" (`:100`, `getStringExtra`, zeker).
  Een foto met bijschrift overschrijft het klembord van de computer (`:140`, zeker). `A/ui/screens/DevicesScreen.kt:117`: gekozen
  bestanden vallen weg als het scherm draait terwijl de kiezer open is (`remember`, zeker). Voorstel: sturen in `graph.scope`,
  `getCharSequenceExtra`, tekst alleen zonder bestanden, `rememberSaveable`.
- **R-B18. De pagina Bestanden op Linux en Windows is niet af** (zeker). `T/browse.rs:76`: mappen worden overgeslagen, er is geen
  upload en een bestand openen kan niet; de Mac kan alles. `T/commands.rs:346`: een map die je sleept of kiest om te sturen
  wordt stil overgeslagen. Voorstel: overnemen van `FilesBrowser.swift`, met de naamcontrole van R-B9.
- **R-B19. Android: een link die met "openen" komt kan verdwijnen** (waarschijnlijk). `A/engine/EngineHost.kt:320`: starten vanuit
  de achtergrond wordt door Android stil geweigerd, en dan staat de link ook niet op het klembord. Voorstel: dan een melding met
  de link en het klembord vullen.
- **R-B20. Android: meldingen die blijven hangen**. "Ontvangen 45%" na een crash (`A/engine/TandemService.kt:385`, waarschijnlijk)
  en Aannemen of Weigeren van een aanbod dat al weg is (`:476`, zeker). Voorstel: wegnemen in `onCreate`, `setTimeoutAfter`.
- **R-B21. Android: de aanwijzer van de gedeelde muis en de tik lopen onderaan uiteen** (waarschijnlijk). `A/live/PointerIn.kt:61`
  gebruikt maten zonder de systeembalken, `A/live/RemoteInput.kt:32` de echte. Voorstel: dezelfde `getRealMetrics`.

Klein, of bewust zo en ter overweging:

- **R-B22. Wat elk apparaat in de circle zonder vraag mag** (bewust, ter overweging; zie R-I6). Bestanden lezen, wijzigen en
  wissen, op Android standaard de hele opslag (`K/files.rs:75`, `:187`). Het wifi-wachtwoord opvragen op Linux en Windows
  (`T/wifi.rs:247`). Tandem op de Mac herstarten (`M/Platform/FeatureReport.swift:142`). Alle meldingen en inlogcodes krijgen,
  wat de schakelaar per apparaat ook zegt (`A/mirror/MirrorListener.kt:79`). Bestanden neerzetten met herkomst `Drag` zonder dat
  de muis er is, alleen op de Mac (`M/Platform/DragLanding.swift:15`, Linux en Windows eisen de gedeelde muis: `T/drag.rs:34`).
  Met een gestolen of vergeten laptop in de circle is dat veel.
- **R-B23. `tandem://send` zonder sleutel** (waarschijnlijk). `M/Model/EngineModel.swift:1451`: een webpagina kan een keuzemenu
  van apparaten laten opkomen voor een pad naar keuze, en het menu toont niet wat er gestuurd wordt (`M/App/TandemApp.swift:160`).
  Voorstel: zulke links zonder sleutel weigeren, of de bestandsnamen tonen.
- **R-B24. Linux: tekst van een melding wordt als opmaak gelezen** (waarschijnlijk). `W/notify.rs:81`: tekst uit een sms of van een
  vreemde via Quick Share gaat rauw naar de meldingsdienst; `a < b` verdwijnt, en een link kan erin. Voorstel: `&<>` vervangen.
- **R-B25. Android, van buitenaf bereikbaar** (klein). `A/engine/BootReceiver.kt:12` kijkt niet welke actie het is (vermoeden:
  een andere app kan Tandem laten crashen). `A/MainActivity.kt:28`: interne acties werken voor elke app. Een Quick Share-link van
  een vreemde opent elk schema (`A/quickshare/QuickShareNotifications.kt:104`), ook `tandem://pair`. Voorstel: actie controleren,
  interne acties via een alias die niet naar buiten staat, alleen http en https.
- **R-B26. Mac: de sudo-regel voor wakker blijven** (waarschijnlijk, klein). `M/Platform/KeepAwake.swift:202`: `visudo` controleert
  een bestand van de gebruiker en `install` kopieert daarna datzelfde pad als root. Voorstel: de regel in het script zelf schrijven.
- **R-B27. Kern, klein** (zeker). `K/files.rs:880`: de buffer is zo groot als het antwoord zegt, niet als gevraagd (weigeren als
  `sent > len`). `K/transfer.rs:297`, `:520`: een half bestand blijft drie dagen staan en kan na een herstart nooit afgemaakt
  worden (bij de start weggooien, of R-I5). `K/transfer.rs:120`: een aanbod dat op een ja wacht verloopt nooit. `K/store.rs:37`:
  het tijdelijke bestand heeft een vaste naam (vermoeden: twee schrijvers tegelijk).
- **R-B28. Android, klein**. Mislukt het opslaan, dan blijft de kopie drie dagen staan (`A/engine/AndroidFiles.kt:47`, zeker). Een
  bestand zonder naam komt zonder extensie aan (`A/engine/EngineHost.kt:442`, zeker). Gebeurtenissen kunnen wegvallen als de app
  achterloopt (`:182`, vermoeden).
- **R-B29. Linux en Windows, klein**. `T/sendwith.rs:26`: `--send --to <id>` stuurt zonder vraag voor elk lokaal programma (de Mac
  eist een sleutel). `T/commands.rs:648`: `open_path` neemt elk pad van elk venster. 428 keer `lock().unwrap()`: een paniek met
  een slot vast legt daarna alles plat (vermoeden).
- **R-B30. De gastinstelling is dode code** (zeker). `K/store.rs:131` zegt dat hij niet meer gebruikt wordt, maar `K/engine.rs:327`,
  `K/ffi.rs:1834`, `M/Model/EngineModel.swift:1352` en `T/commands.rs:207` bestaan nog, zonder knop. De tekst "Gasten en familie"
  verderop zegt nog dat hij gebouwd is. Voorstel: weghalen en die tekst bijwerken.

### R-D. Slepen en neerzetten

Wat er nu is, per richting:

| Van, naar | Over de rand met de gedeelde muis | In het venster van de app |
| --- | --- | --- |
| Mac naar Mac, Linux, Windows | ja: bestand, plaatje, tekst (Mac als hoofd) | laten vallen op een apparaat: ja |
| Linux of Windows naar Mac | ja, alleen bestanden, alleen als bediende computer | n.v.t. |
| Linux of Windows naar buiten | alleen als bediende computer, niet met de eigen muis | laten vallen: gaat altijd naar het gekozen apparaat (R-D11) |
| naar Android | nee: het bestand komt in Downloads met een gewone melding | n.v.t. |
| vanaf Android | nee | geen drop van een andere app in Tandem |
| uit Tandem slepen (ontvangen of bestand op afstand) | n.v.t. | nergens |

- **R-D1. Linux: een gesleept bestand heet daarna "naam 2.ext"** (zeker). `T/drag.rs:198` (`place`): het bestand staat al in de
  downloadmap (`T/engine.rs:68`), en `land` (`T/drag.rs:167`) verplaatst het naar diezelfde map, ziet dat de naam bezet is (door
  zichzelf) en telt door. Hetzelfde op de Mac als het voorste Finder-venster de downloadmap is (`M/Platform/DragLanding.swift:57`).
  Voorstel: niets doen als bron en doel dezelfde map zijn.
- **R-D2. Windows: van een sleep met meer bestanden komt alleen het eerste onder de aanwijzer** (zeker). `T/drag.rs:82` start een
  systeemsleep per bestand dat binnen is; `W/dragsource.rs:48` weigert een tweede zolang de eerste loopt, de rest gaat naar het
  bureaublad. Voorstel: wachten tot alle bestanden van het aanbod binnen zijn (het aantal staat in `ShareOffered`).
- **R-D3. Een groot bestand kun je pas neerzetten als het helemaal binnen is** (zeker, ontwerp). Mac `M/Platform/DragLanding.swift:28`
  en `DragCarrier.swift:30`, Windows `T/drag.rs:75`, Linux `T/drag.rs:100`. Merk je: je laat los op het andere scherm en er
  gebeurt niets; seconden later hangt er ineens een icoon onder de aanwijzer of ligt het bestand op het bureaublad. Voorstel
  (groot, R-I1): bij het oversteken meteen een plaatshouder onder de aanwijzer met voortgang (namen en groottes staan al in het
  aanbod), en neerzetten met een belofte: Mac `NSFilePromiseProvider`, Windows `CFSTR_FILEDESCRIPTOR` met `FILECONTENTS`, Linux
  XDS of het kaartje met voortgang.
- **R-D4. Android doet niet mee** (zeker). Nergens `dragAndDropTarget`, `dragAndDropSource` of `startDragAndDrop`. Een bestand dat
  met de gedeelde muis naar de telefoon gesleept wordt, wordt wel zonder vraag aangenomen (`A/engine/TandemService.kt:179`) maar
  komt in Downloads met een gewone melding, los van waar je losliet; `A/live/PointerIn.kt` zet de knop bij binnenkomst op los,
  dus het loslaten doet niets. Is de muis al terug voor het aanbod verwerkt is, dan komt er toch een vraag. Voorstel in stappen:
  (a) een drop van een andere app op een apparaatkaart (`dragAndDropTarget` met `requestDragAndDropPermissions`), (b) ontvangen
  bestanden uit Tandem slepen (`DRAG_FLAG_GLOBAL` met leesrecht), (c) bij de gedeelde muis een kaartje naast de aanwijzer in de
  overlay, met Openen, Delen en Tonen, en plakken in het veld onder de aanwijzer via de toegankelijkheidsdienst.
- **R-D5. Mac: slepen uit Foto's, Mail, Berichten, Notities of een browser gaat niet of slecht mee** (waarschijnlijk, te zien op
  de Mac). `M/Platform/PointerShare.swift:471` (`dragContents`) leest alleen echte bestandsadressen, dan tekst, dan een plaatje.
  Apps die een bestand beloven vallen erbuiten: een video of pdf gaat niet mee, een foto wordt een nieuwe png zonder naam, datum
  of origineel. Voorstel: `NSFilePromiseReceiver` lezen en de beloofde bestanden eerst in een eigen map laten zetten.
- **R-D6. Mac: een plaatje uit een browser gaat als webadres in tekst mee** (zeker in de code). Zelfde functie, regel 476: tekst
  wordt voor het plaatje geprobeerd. Voorstel: volgorde bestand, belofte, plaatje, tekst; of beide sturen en de ontvanger laten
  kiezen naar waar het losgelaten wordt.
- **R-D7. Mac: een bestand dat laat aankomt neemt de aanwijzer over** (zeker in de code). `M/Platform/DragCarrier.swift:99`: het
  paneeltje ligt tot 30 seconden precies onder de aanwijzer en vangt de volgende klik en het scrollen; een gewone klik zet de
  bestanden weg en haalt Finder naar voren (`DragLanding.swift:52`). Voorstel: alleen onder de aanwijzer hangen als het bestand
  binnen 2 seconden na het oversteken binnen is of de knop nog vast is; anders een kaartje naast de aanwijzer zoals op Linux.
  Scrollen altijd doorlaten.
- **R-D8. Mac: bestanden die na het begin van de sleep binnenkomen gaan naar het bureaublad** (zeker). `DragCarrier.swift:31`
  (`!dragging`) en `DragLanding.swift:36`. Merk je: van vijf foto's landen er twee waar je losliet. Voorstel: zie R-D2 of R-D3.
- **R-D9. Na elke sleep blijft een kopie in Downloads achter** (zeker). Het bestand komt eerst in de downloadmap
  (`M/Platform/Files.swift:15`, `T/engine.rs:68`) en de systeemsleep kopieert daarna (`DragCarrier.swift:147`, `W/dragsource.rs:174`).
  Voorstel: bestanden met herkomst `Drag` in een eigen map in de datamap ontvangen (zoals `clipboard`), verplaatsen toestaan, en
  die map na een dag opruimen.
- **R-D10. Een map slepen** (zeker). Vanaf Linux en Windows wordt een map stil overgeslagen (`T/edge.rs:79`); met alleen mappen
  gebeurt er niets. Vanaf de Mac wordt het een zip die een zip blijft (`M/Platform/Files.swift:86`). Voorstel: "Mappen versturen"
  (staat hieronder al) in de kern bouwen, met relatieve paden per bestand.
- **R-D11. Linux en Windows: een drop in het venster gaat altijd naar het gekozen apparaat** (zeker). `windows/ui/js/main.js:266`:
  laat je los op een ander apparaat in de zijbalk, dan gaat het toch naar het geselecteerde; op de pagina Bestanden wordt het
  gestuurd in plaats van in de open map gezet; is het apparaat offline, dan gebeurt er niets en zegt de app niets. Het trayvenster
  neemt geen drop. Voorstel: het doel bepalen uit de plek van de drop (`elementFromPoint` met `data-device-id`), een toast bij
  offline, een drop per rij in het paneel.
- **R-D12. Mac: een drop in het venster** (`M/UI/DeviceDetail.swift:602`, `MenuBarPanel.swift:405`). Een weblink uit de browser
  wordt als bestand behandeld en geeft een vreemde fout (zeker). Beloofde bestanden uit Foto's, Mail en Safari worden geweigerd
  (waarschijnlijk). Het Dock-icoon neemt geen bestanden (geen `CFBundleDocumentTypes`) en het menubalkicoon ook niet. Voorstel:
  weblinks en tekst als `shareText` sturen, beloften ontvangen, bestandssoorten aanmelden voor het Dock, en het paneel openen als
  je met een sleep boven het menubalkicoon hangt.
- **R-D13. Uit Tandem slepen kan nergens** (zeker). Geen `onDrag` of `draggable` op de Mac, niets in het Tauri-venster, niets op
  Android. Voorstel: ontvangen bestanden in de lijst sleepbaar maken (Mac `.draggable`, Windows met `W/dragsource.rs`, Android
  zie R-D4), en bestanden op afstand met een belofte (zie R-D3).
- **R-D14. Windows: de strook aan de rand staat alleen op het hoofdscherm, en is een heel webvenster** (zeker). `T/edge.rs:99`
  gebruikt `primary_monitor`; hij wordt bij elke binnenkomst van de aanwijzer opnieuw als WebView gemaakt (`:101`). Voorstel:
  een gewoon Win32-venster in `winsys` met `IDropTarget`, op de rand van het scherm waar de buur zit.
- **R-D15. Tekst en plaatjes slepen over de rand kan alleen vanaf de Mac** (zeker). Linux leest alleen `text/uri-list`
  (`W/edgecatch.rs:117`), Windows alleen paden (`T/edge.rs:118`). Voorstel: ook `text/plain` en `image/png` lezen.
- **R-D16. Mac: de map van het voorste Finder-venster wordt buiten de hoofddraad met AppleScript gevraagd** (waarschijnlijk).
  `M/Platform/DragLanding.swift:48`, `:77`: `NSAppleScript` hoort op de hoofddraad, en de eerste keer komt midden in een sleep de
  vraag of Tandem Finder mag bedienen. Voorstel: `NSUserAppleScriptTask` met een tijdslimiet, toestemming vooraf via "Wat werkt".
- **R-D17. Mac: de muis van de hele Mac hangt aan de hoofddraad van Tandem** (waarschijnlijk, eerst meten). De gebeurtenistap zit
  op de hoofdlus (`M/Platform/PointerShare.swift:321`) en leest in de callback het sleepklembord en maakt er zo nodig een png van
  (`:382`, `:477`). Voorstel: de tap op een eigen draad, de inhoud van een sleep een keer lezen bij het oversteken.
- **R-D18. Mac: mislukt het sturen, dan is de sleep al afgebroken** (zeker, klein). `PointerShare.swift:447`: Escape en loslaten
  gaan meteen, het sturen volgt 250 ms later (`:431`). Voorstel: pas afbreken als het aanbod verstuurd is, of de wachtrij (R-I4).
- **R-D19. Klein**: de map `Tandem drag` met gesleepte plaatjes wordt nooit opgeruimd en het plaatje wordt twee keer geschreven
  (`PointerShare.swift:382`, `:417`, `:478`); de strook op Linux maakt bij elke klik een nieuwe verbinding met de X-server
  (`T/edge.rs:59`); Linux en Windows als hoofdcomputer kunnen nog niet slepen met hun eigen muis (staat al verderop).

### R-V. Verbeteringen

Accu en data:

- **R-V1. Android stuurt ongeveer elke minuut een statusbericht, ook met het scherm uit** (zeker in de code, kosten waarschijnlijk).
  `A/engine/StatusReporter.kt:189`: de vrije opslag gaat in exacte bytes mee en is dus bijna altijd anders (`:140`). Voorstel:
  afronden op 1 GB, of opslag hooguit elk kwartier. Doorgeven aan de sessie die aan zuinigheid werkt.
- **R-V2. Android: elk ontvangen bestand kost twee keer zijn grootte en wordt twee keer geschreven** (zeker).
  `A/engine/AndroidFiles.kt:47`: eerst naar de eigen opslag, dan een kopie naar Downloads. Voorstel: de kern rechtstreeks in een
  wachtend MediaStore-bestand laten schrijven (`openDownload(naam, soort, grootte)` geeft een descriptor terug).
- **R-V3. Android: een grote overdracht kan stilvallen met het scherm uit** (waarschijnlijk). Er wordt geen wakelock of wifilock
  vastgehouden tijdens een overdracht (`A/engine/TandemService.kt`). Voorstel: beide, met een tijdslimiet, zolang er iets loopt.
- **R-V4. Bluetooth de hele dag op de snelle stand** (waarschijnlijk). De telefoon adverteert voor het horloge op `BALANCED`
  zolang het horloge weg is (`A/watch/PhoneBleServer.kt:150`); de Mac scant met dubbelen aan zolang een telefoon offline is
  (`M/Platform/BleMessenger.swift:152`). Voorstel: na een minuut `LOW_POWER`; scannen in blokjes en afbouwen.
- **R-V5. Timers en rondvragen zonder einde** (zeker, klein). Mac: `M/Platform/ControlBridge.swift:34` elke 2 s en
  `BatteryBridge.swift:27` elke 5 s. Linux: `T/lid.rs:46` elke seconde, `T/unlock.rs:33` elke 2 s. Kern: `K/engine.rs:985` vraagt
  elke 5 s de netwerkadressen op. Voorstel: op gebeurtenissen (logind `PropertiesChanged`, apparaten veranderd) in plaats van de klok.

Simpeler en beter:

- **R-V6. Namen een keer schoonmaken in de kern.** Apparaatnamen bij hernoemen en koppelen (`K/circle.rs:204`, `:234`): geen
  stuurtekens, een maximale lengte; dat beschermt elke app en R-B2 in een keer. Bestandsnamen: nu zes eigen versies
  (`K/transfer.rs:589`, `K/quickshare/transfer.rs:161`, `M/Platform/Files.swift:30`, `T/engine.rs:71`, `T/browse.rs:40`,
  `T/drag.rs:198`), elk met andere gaten. Een functie voor "veilige naam" en een voor "vrije naam in deze map".
- **R-V7. In de kern op positie lezen** (`read_at`) bij het bedienen van een bestand (`K/transfer.rs:447`). Lost R-B6 op en maakt
  het vasthouden van descriptors op Android eenvoudiger.
- **R-V8. Lint laat de bouw niet falen** (`android/app/build.gradle.kts:102`). Voorstel: `NewApi` als fout, dan was R-B4 gevonden.
- **R-V9. Vrije ruimte vooraf controleren.** Elk apparaat meldt zijn vrije opslag al in de status; de afzender kan vooraf zeggen
  dat het niet past in plaats van halverwege te stranden (`K/transfer.rs:77`, `:303`).
- **R-V10. Dubbele logica naar de kern.** De toestand van een wifi-aanbod staat in `M/Platform/WifiShare.swift` en `T/wifi.rs`;
  de updater (release lezen, versies vergelijken) in Swift en Rust.
- **R-V11. Grote bestanden splitsen**: `K/ffi.rs` (3556 regels), `M/Model/EngineModel.swift` (1709), `M/UI/HealthSettings.swift`
  (1600), `windows/ui/js/pages.js` (1467). Minder botsingen tussen agents.

### R-I. Ideeen voor nieuwe functies

- **R-I1. Neerzetten met een plaatshouder** (groot). Bij het oversteken hangt er meteen iets onder de aanwijzer, met voortgang; je
  laat los waar je wilt en het bestand komt daar zodra het binnen is. Lost R-D3, R-D7 en R-D8 op.
- **R-I2. Echte mappen sturen** (middel). Staat al op de lijst; ook de basis voor slepen (R-D10) en de pagina Bestanden (R-B18).
- **R-I3. De telefoon doet mee met slepen** (middel). R-D4 in drie stappen; past bij tablets, vouwtelefoons en de bureaubladmodus.
- **R-I4. Wachtrij voor apparaten die weg zijn** (middel). Nu "was offline" en zelf opnieuw sturen; met een wachtrij gaat het
  vanzelf zodra het apparaat terug is, zichtbaar bij Gedeeld.
- **R-I5. Hervatten na een herstart** (middel). Het aanbod bewaren, zodat een halve overdracht verder gaat (R-B27).
- **R-I6. Vertrouwen per apparaat** (middel). Bij het koppelen kiezen: eigen apparaat, of beperkt (geen wissen, geen ontgrendelen,
  geen bediening, geen wifi-wachtwoord zonder vraag). Antwoord op R-B22.
- **R-I7. Een plank aan de schermrand** (middel tot groot). Bestanden, tekst of plaatjes parkeren op een plank die op elk apparaat
  te zien is; erin slepen op het ene, eruit op het andere, ook zonder gedeelde muis en ook met de telefoon. **Hoeft voor nu
  niet** (Mark, 2026-11-14).
- **R-I8. Een ontvangen bestand zo uit de melding slepen** (middel). Het logische vervolg op een overdracht; Windows kan
  `W/dragsource.rs` hergebruiken.
- **R-I9. Tekst of een link op een apparaat laten vallen** (klein). Wordt klembord of "open daar"; `shareText` bestaat al.
- **R-I10. Gedeelde klembordgeschiedenis**: geschrapt (2026-11-14). De geschiedenis met vastzetten bestaat al op alle vier de
  apps (PARITY.md). Nieuw zou alleen zijn dat de lijst en wat is vastgezet op elk apparaat gelijk zijn; dat is de moeite niet.
- **R-I11. Een map volgen** (groot). Foto's van de telefoon gaan vanzelf naar een map op de computer of de Hub. Dit is in feite
  wat Syncthing doet (opmerking van Mark, 2026-11-14). Voorstel: niet bouwen; hooguit later alleen "nieuwe foto's van de telefoon
  naar een computer", in een richting.
- **R-I12. "Stuur als klembord" in het deelmenu van Android** (klein). Een plaatje komt op het klembord van de Mac in plaats van
  in Downloads; de herkomst `Clipboard` bestaat al.
- **R-I13. Gevoelig klembord herkennen** (klein tot middel). Wat uit een wachtwoordmanager komt krijgt een merk mee, en Android
  toont het dan niet in de voorvertoning. Vraagt een veld in het bericht.
- **R-I14. Opnieuw proberen en resterende tijd** (klein). Een knop bij een mislukte overdracht, snelheid en tijd bij een lopende.
- **R-I15. Tegel "Laatst ontvangen" op Android** (klein). Opent het nieuwste bestand of zet het op het klembord.

Uit O+ Connect van Oppo (2026-11-14, alleen gelezen in berichten en een paar ervaringen, niet zelf geprobeerd): het heeft geen
muis die over de schermrand naar de telefoon gaat. Slepen gaat daar via het venster met het scherm van de telefoon op de computer,
en via een bestandenlijst van de telefoon. Een tester noemt het slepen met de aanwijzer "soms lastig". Wat eruit te halen is:

- **R-I16. Laten vallen op het telefoonvenster** (middel). Een bestand dat je op het venster met het scherm van de telefoon laat
  vallen gaat naar de app die daar voor staat (bij Oppo: zo een chat van WhatsApp in). Tandem heeft dat venster al. De telefoon
  deelt het bestand dan met de app die voor staat (`ACTION_SEND` met dat pakket). Dit is de kortste weg naar "slepen naar de
  telefoon" en hoort bij P8.
- **R-I17. Bestanden van de telefoon op soort en recent, met zoeken** (middel). De pagina Bestanden toont nu alleen mappen. Oppo
  toont foto's, video's, documenten en "recent", en zoekt door de hele opslag. Kan met MediaStore op de telefoon.
- **R-I18. Uit de bestandenlijst van de telefoon slepen naar de computer** (middel). Is R-D13 voor bestanden op afstand.
- Niet over te nemen: tot vijf apps van de telefoon als losse vensters op de computer. Dat vraagt rechten die alleen de maker van
  de telefoon heeft.

Meer ideeen (2026-11-14):

- **R-I19. Sleepdoelen bij de aanwijzer** (middel). Zodra je een bestand begint te slepen verschijnen de apparaten als bolletjes
  vlak bij de aanwijzer; loslaten op een bolletje stuurt. Werkt zonder gedeelde muis en zonder het venster van Tandem te zoeken.
- **R-I20. Zwevend plaatje van een schermfoto van de telefoon** (klein tot middel). Een schermfoto komt als klein plaatje in de
  hoek van de computer, zoals macOS met zijn eigen schermfoto's doet; je sleept het zo een app in, of het verdwijnt vanzelf.
- **R-I21. Een paneel Onderweg** (klein). Een plek voor alles wat loopt, wacht op een ja, in de wachtrij staat of mislukt is, met
  Opnieuw en Stop. Hoort bij P2 en P3. **Gekozen door Mark (2026-11-14)**, zie P3b.
- **R-I22. Sturen tussen twee andere apparaten** (middel). Vanaf de Mac een bestand van de telefoon naar de Linux-pc laten gaan,
  zonder omweg over de Mac. Bestanden op afstand bestaan al; dit is een opdracht aan het ene apparaat om bij het andere op te halen.
  Voorbeeld: je zit achter de Mac en wilt een video van je telefoon op de Linux-pc hebben. Nu haal je hem eerst naar de Mac en stuur
  je hem door: twee keer overdragen en twee keer opslag. Hiermee zegt de Mac tegen de telefoon: stuur dit naar de Linux-pc.
  **Gekozen door Mark (2026-11-14)**, zie P9.

Horloge (2026-11-14): Mark vond deze ideeen niet goed genoeg, dus niet opnieuw voorstellen: vergrendelen bij weglopen en
ontgrendelen bij terugkomen, de kroon als draaiknop voor de computer, meldingen die je volgen, seintjes op de pols over je
apparaten, hartslag in beeld bij een opname, een zoeker op de pols, dicteren naar de computer.

Verder (2026-11-14, nog niet gekozen):

- **R-I30. Regels** (een pagina "als dit, dan dat"): komt er nooit (Mark, 2026-11-14). Niet opnieuw voorstellen.
- **R-I31. Open op het andere apparaat** (klein). In het deelmenu van Android en bij rechtsklik op de computers: het bestand gaat
  over en opent daar meteen. Voor links bestaat dit al (`open` in `ShareText`), voor bestanden niet.
- **R-I32. Sneller sturen zonder gedeeld netwerk** (groot). Zitten telefoon en computer niet op hetzelfde netwerk (onderweg, of
  een gastnetwerk dat apparaten van elkaar scheidt), dan gaat er nu alleen iets over als Tailscale aan staat; Bluetooth doet alleen
  kleine berichten, geen bestanden. Idee: voor een bestand zet de telefoon een tijdelijk eigen wifi-netwerk op (te onderzoeken:
  `LocalOnlyHotspot` van Android, zonder internet, zonder mobiele data en zonder dat een instelling verandert), geeft naam en
  wachtwoord over Bluetooth door, de computer stapt over, het bestand gaat op wifi-snelheid, en daarna gaat de computer terug naar
  zijn eigen netwerk. De prijs: de computer is zolang van het internet af. Tussen twee computers zonder telefoon kan het zo niet.
  Mark: klinkt goed, maar hoeft nog niet gebouwd te worden (2026-11-14).

### R-T. Testen op echte toestellen (voorstel)

Stand 2026-11-14: de Mac en de Oppo (Android 17, Tandem 0.3.15, aan adb) mogen gebruikt worden; de Xperia niet. Gedaan: R-B5.

Niets hiervan is op een toestel gezien. Mark kan de Xperia en de Oppo aan adb leggen en toegang geven tot de Linux-laptop en een
Windows-pc. Voorstel voor de volgorde, steeds met de dev-app en een eigen datamap:

1. Mac met Linux: R-D1 (naam), R-D5 en R-D6 (slepen uit Foto's, Mail en Safari), R-D7 (een bestand van 1 GB), R-D9.
2. Mac met Windows: R-B2 (Sturen naar met de naam van de Mac), R-D2 (vijf bestanden), R-D14 (tweede scherm).
3. Telefoons: R-B1 (met `adb shell am start` een deelverzoek met `EXTRA_SHORTCUT_ID`), R-B6 (een bestand naar Mac en Linux
   tegelijk), R-B7 (60 foto's), R-B15 (foto's uit de cloud), R-V1 (statusberichten tellen met het scherm uit), R-D4.
4. Mac alleen: R-B5 (Controlecentrum), R-B16 (een grote map), R-D17 (aanwijzer meten terwijl de app bezig is).

## Nieuwe functies (gekozen door Mark, 2026-10-29), nog te bouwen, op alle apparaten

- **De muis besturen met je ogen** (gevraagd 2026-11-10): de cursor volgt waar je kijkt, via de gewone camera; knipperen of even stil blijven kijken klikt. macOS heeft het zelf niet: ook in macOS 27 alleen Head Pointer (hoofd) en Dwell, eye tracking is er alleen op iPhone en iPad. Vergeleken (2026-11-10, niet zelf getest; geen enkel project noemt gemeten nauwkeurigheid):
  - **Basis: [EyeGestures](https://github.com/NativeSensors/EyeGestures)** (GPL-3.0, past bij onze AGPL-3.0): het verst ontwikkeld (658 sterren, 540 commits), Python en JavaScript met een Rust-engine (V4) die desktop en web delen. Die Rust-engine past in `tandem-core`, dus één keer voor Mac, Linux en Windows. Geeft een kijkpunt op het scherm; de muis zelf sturen doen wij al (de gedeelde muis).
  - **Voorbeeld voor de Mac: [shaal/eye-tracker](https://github.com/shaal/eye-tracker)** (MIT, klein en nieuw): MediaPipe-irispunten, kalibratie per persoon met ridge regression (9 punten, niet 5), knipperen of een knipoog klikt, de muis via CGEvent. Noemt eerlijk 1,5 graad (ongeveer 45 px) als plafond voor een webcam zonder infrarood.
  - **Ideeën: [EyeTrax](https://github.com/ck-zhang/EyeTrax)** (MIT): kalibratie in 9 of 5 punten, lissajous of dicht raster, en afvlakking met Kalman. Niet gekozen: [GazeTracking](https://github.com/antoinelame/GazeTracking) geeft alleen een kijkrichting, eye-mouse-tracking heeft geen licentie.
  - Op de Mac kan ook Vision van Apple de pupillen vinden (`VNFaceLandmarks2D`), zonder MediaPipe. Eerlijk naar Mark: een webcam raakt grote knoppen, geen kleine menu's of tekst. Op elk apparaat met een camera: de computers en de telefoon (die als camera voor een computer zonder).
- **Speelser Material You, zoals PixelPlay** (gevraagd 2026-11-08, voor heel Tandem): Mark noemt de muziekspeler PixelPlay (com.theveloper.pixelplay) als voorbeeld. Tegels met eigen tonale kleuren (primary-, secondary- en tertiaryContainer), iconen in een eigen rondje, grote getallen met korte tekst, speelse vormen in plaats van strak. Aanleiding: de rusthartslag was slecht leesbaar. De horlogepagina van de telefoon is al zo (branch claude/horloge-link); de rest van de app en de computers volgen.
- **Back-up, wat nog kan** (2026-11-08): de andere apparaten bewaren iconen, vastgezet en geluid per apparaat onder de oude id van een gereset apparaat. Na opnieuw koppelen kan "dit was vroeger X" die overzetten. Ook de instellingen die alleen op het horloge staan (muissnelheid, knijpen, slaap vanzelf herkennen) via de telefoon in de back-up.

- **Status-chips op de apparaatpagina** (gemeld 2026-11-06): de rij chips bovenaan loopt soms door naar een tweede regel. De knoppen zelf zijn gedaan: computers hebben op de Mac drie kolommen van vier, wat niet kan is grijs en zegt waarom. Op Linux en Windows staan ze nog als losse knoppen achter elkaar, niet in kolommen; op Android is het een lijst.
- **Uit de securitycheck van 2026-11-05, nog te doen**: Dependabot staat uit op de repo en `cargo audit` is hier niet geinstalleerd, dus afhankelijkheden zijn niet nagelopen (keuze van Mark). Op de Mac telt een gekoppeld apparaat zonder "nooit" als mag bedienen, op Linux en Windows moet `remote_input` per apparaat aan: gelijktrekken? `Dial` belt zonder vraag voor elk gekoppeld apparaat. `networksetup` krijgt het wifi-wachtwoord als argument als `CoreWLAN` faalt.
- **`tandemd` met een lang pad**: is de map van `--data-dir` te lang voor een Unix-socket, dan start elk commando stil een eigen engine in plaats van de draaiende te vragen. Moet een duidelijke fout worden.
- **Garmin Forerunner 255 in Tandem** (gevraagd 2026-11-05): het horloge blijft zoals het is, zonder eigen app erop. Tandem op de telefoon
  spreekt Garmins eigen Bluetooth-protocol (GFDI, nagebouwd, niet officieel): meldingen, bellen, muziek, en slaap, stappen en trainingen
  als FIT-bestanden. Gadgetbridge laat zien dat het kan: het noemt de 255 en 255 Music "mostly supported", koppelen zonder Garmin-app, en
  slaap via de widgets. Eerst met Gadgetbridge op een echt horloge kijken hoe goed het is. Gadgetbridge is voor zover bekend AGPL, dus de
  licentie bekijken voordat er code wordt overgenomen. Muis, pinch en eigen analyse van ruwe slaapdata kunnen hiermee niet; de muis kan
  misschien met een Connect IQ-app (Bluetooth als centrale, de 255 staat op Garmins lijst, gyrosnelheid nog niet nagekeken).
- **Sonos op het horloge** (gevraagd 2026-11-06): kijken of de Sonos-bediening uit de PixelPlayer-mod ook op de Pixel Watch kan, via de telefoon.
- **De hele dag hartslag bijhouden en inslapen daaraan herkennen** (gevraagd 2026-11-06): continu meten en conclusies trekken, zoals de daling als iemand gaat slapen, in plaats van steeds bedtime mode aanzetten. Bedtime mode wordt dan een aanwijzing dat iemand bijna gaat slapen. Eerst meten wat het de batterij kost.
- **Rustig wakker worden met het horloge** (gevraagd 2026-11-06): instelbaar dat het horloge vlak voor de wekker op de telefoon zacht begint te trillen en langzaam sterker wordt, zodat je al een beetje wakker bent als de wekker afgaat. De telefoon kent de volgende wekker en geeft die door aan het horloge.
- **Middagdutjes herkennen** (gevraagd 2026-11-06): de automatische slaapherkenning luistert nu alleen van 21:00 tot 11:00. Eventueel ook overdag, als dat geen batterij of foute meldingen kost.
- **Slaapscore en readiness-score** (gevraagd 2026-11-06): één cijfer per nacht uit duur, onderbrekingen, fasen en regelmaat, en elke ochtend een readiness-score uit die nacht, je hartslag in rust tegenover je eigen gemiddelde en de dagen ervoor. Eerst genoeg eigen nachten verzamelen en eerlijk zijn over wat ontbreekt: HRV hebben we nu niet, omdat de ruwe PPG is afgeschermd.
- **Een eigen plek voor gezondheid** (gekozen 2026-11-06): slaap, stappen en trainingen staan nu door de rest heen. Op de telefoon en computers een eigen pagina, op het horloge een tweede icoon uit dezelfde app. Alleen te zien met een gekoppeld horloge, of als het handmatig is aangezet in de instellingen.
  - Moet erin: dutjes, slaapscore (staat hieronder ook), tijdlijn van de nacht, regelmaat van bedtijden, rusthartslag, een seintje als rusthartslag en huidtemperatuur afwijken, hartslag de hele dag, stappendoel en actieve minuten, weekoverzicht, slim wekken, exporteren, en importeren uit Health Connect.
  - Hoeft niet: slaapschuld en bedtijdadvies, "wat helpt jouw slaap", ademoefeningen.
- **Gezondheid, volgende ronde** (gevraagd 2026-11-09, na de nieuwe indeling met overzicht en een pagina per deel; op alle apparaten):
  - Een maand- en jaaroverzicht naast de week, voor slaap, stappen, actieve minuten en rusthartslag. **Maand gedaan** (2026-11-10): een week terugbladeren en een maandkalender per onderdeel. Een jaaroverzicht nog niet.
  - Het verloop van de huidtemperatuur per nacht: het horloge meet die al. Tegenover je eigen gewone waarde, niet als absoluut getal.
  - HRV. Eerst uitzoeken of het kan: de ruwe PPG is afgeschermd (zie de slaapscore hierboven), dus misschien alleen via Health Services of helemaal niet. Eerlijk zeggen als het niet kan.
  - Een slaapdoel en een herinnering om naar bed te gaan. **Standaard uit.** Een herinnering die je zelf aanzet, geen advies, dus geen botsing met "bedtijdadvies hoeft niet" hierboven.
  - Reeksen, zoals het aantal dagen op rij dat je stappendoel is gehaald.
  - Een pagina per training met hartslagzones (tijd per zone, uit je maximale hartslag).
  - Een weekoverzicht als melding, bijvoorbeeld op zondagavond, met slaap, stappen en rusthartslag tegenover de week ervoor.
- **Sport op het horloge** (gekozen 2026-11-05): trainingen met GPS op de Pixel Watch 2, met afstand, tempo en route, en die gegevens
  naar telefoon en computers, net als de slaapgegevens.
- **Testen zodra de Linux-laptop aan staat: een gesprek op de laptop** (gevraagd 2026-11-04): de laptop als Bluetooth-headset van de Xperia,
  met de rol `hfp_hf` van PipeWire. Eerst kijken of dat los van Tandem echt werkt: verbinden, spraak beide kanten op tijdens een echt
  gesprek, en wat er gebeurt met een Bluetooth-headset aan de laptop. Werkt het, dan pas de knop in het belkaartje op Linux bouwen.
- **Inloggen op afstand op een vergrendelde Mac** (gevraagd 2026-11-01): gebouwd in 0.2.61. De Mac logt zelf in op zijn eigen Scherm delen
  (127.0.0.1, Apple-login met het wachtwoord uit de sleutelhanger) en stuurt dat beeld als gewone H.264-sessie, dus elke kijker werkt.
  Na ontgrendelen gaat de sessie verder met de gewone opname. Werkt niet na een herstart, uitloggen of slaap.
- **Foto bij een gesprek** (gevraagd 2026-11-02): de foto van het contact, of de bitmoji/profielfoto uit de melding van een app als
  Snapchat (`EXTRA_CALL_PERSON` met zijn icoon, of het grote icoon), klein meesturen met het gesprek en tonen op het belkaartje van
  Mac, Windows en Linux. Vraagt een nieuw veld in `CallMsg`.
- **Slapen melden op Windows en Linux** (2026-11-02): de Mac zegt nu "slaapt" voor hij slaapt; Windows en Linux zeggen niets, en
  heten dan offline. Linux met een delay-inhibitor van logind, Windows met `PBT_APMSUSPEND`.
- **Mappen versturen, vanaf elk apparaat** (gevraagd 2026-11-01): een hele map sturen, met de mappen erin, van en naar Mac, Android,
  Windows en Linux.
- **Linux vraagt steeds toestemming** (gemeld 2026-11-01, opnieuw 2026-11-06): de InputCapture-portal van Fedora 44 is versie 1 en kan niets onthouden. Tandem opent die sessie daar nu pas als iemand op Start drukt onder de schermen of de gedeelde muis aanzet. Nog na te gaan: wanneer GNOME toch weer vraagt om scherm en invoer, want daarvoor bewaart Tandem al tokens. Eventueel een snelle Start in het traymenu.
- **Ontgrendelen met een vingerafdruk** (gevraagd 2026-11-01): gebouwd in 0.2.65 voor de Mac als bron, Android en de Mac als kijker,
  in 0.2.66 ook een vergrendelde Linux-pc (logind) met een knop Ontgrendel op zijn pagina. De
  telefoon controleert de vingerafdruk en de Mac gaat daarop af. Open: Windows Hello op een Windows-kijker (vraagt de `windows`-crate,
  eerst aan Mark vragen), en het echte inlogscherm van macOS is nog niet met de hand geprobeerd.
- **Vergrendelde Windows- en Linux-pc bereiken** (gevraagd 2026-11-01): Windows kan het met een eigen dienst die als SYSTEM draait,
  het inlogscherm (Winlogon) vastlegt en de toetsen doorgeeft, zoals Chrome Remote Desktop en RustDesk; eenmalig installeren met
  beheerdersrechten. Linux: op GNOME (Wayland) kan het niet, getest 2026-11-01: Mutter laat geen nieuwe sessie van GNOME Remote Desktop
  toe zolang het scherm vergrendeld is. Alleen een sessie die al openstond voor het vergrendelen blijft werken, met het deel-icoon
  van GNOME steeds in beeld. X11 (met een eigen dienst) en KDE nog niet geprobeerd. Alleen te testen op een echte pc.
- **Mac dichtgeklapt laten werken** (gevraagd 2026-11-01): wakker houden zoals Amphetamine. Inactief slapen tegenhouden kan zonder
  beheerder; dichtgeklapt wakker blijven vraagt `pmset disablesleep` met het beheerderswachtwoord, en zonder scherm is er niets om
  op te nemen (een scherm van software zou dat oplossen).
- **Met de Developer ID (gekozen 2026-10-29, eerst releases ondertekenen en notariseren met team X8Y2M32MNQ; 0.2.43 neemt die al aan):**
  1. Telefoon als echte webcam op de Mac (Camera Extension) en op Windows (zie verderop). Mac gebouwd (2026-10-29, `macos/CameraExtension`,
     `VirtualCamera.swift`): komt alleen in de app met het provisioning profile van de Developer ID (System Extension), secret
     `DEVELOPER_ID_PROFILE_B64`. Een app die Tandem Camera kiest zet de telefooncamera aan zonder venster.
  2. Telefoon als microfoon van de computer: een invoerapparaat in macOS (Audio Server-plugin), op Windows en Linux een virtueel
     invoerapparaat. Mac en Linux gebouwd in 0.2.53 (`macos/AudioDriver`, `PhoneMicrophone.swift`, `virtual_audio.rs`), nog niet
     gehoord. Windows staat in PARITY.md.
  3. Telefoon als echte geluidsuitvoer: in het geluidsmenu van macOS zoals AirPods, in plaats van het afgetapte systeemgeluid; Windows
     en Linux hetzelfde als uitvoerapparaat. Mac en Linux gebouwd in 0.2.53 (Tandem Speaker, `SpeakerCapture.swift`), nog niet gehoord.
  4. De bestanden van de telefoon als vaste plek in de Finder-zijbalk (File Provider), in plaats van een gekoppelde schijf; Windows
     en Linux zo dicht mogelijk daarbij (Cloud Files API, een GVfs- of FUSE-mount). Mac gebouwd (2026-10-29,
     `macos/FileProviderExtension`, `FilesInFinder.swift`), nergens geïnstalleerd gezien: komt alleen in de app met de Developer ID en
     het profile (zelfde voorwaarde als de camera, want de app krijgt de app group daar), anders blijft de gekoppelde schijf. Linux
     gebouwd (`sidebar.rs`: GVfs-mount en een GTK-bladwijzer), nooit gezien. Nog te doen: **Windows met de Cloud Files API**
     (`CfRegisterSyncRoot`, een sync root in de navigatie van de Verkenner met plaatshouders die bij openen worden opgehaald), een
     grote klus; tot dan is de knop daar grijs en zegt waarom.
  5. "Stuur met Tandem" bij rechtsklik in Finder (Finder Sync of een Services-menu), in de Verkenner van Windows en in Nautilus.
     Bestond al: het Services-menu van de Mac (`NSServices` in Info.plist), `sendwith.rs` voor Nautilus, Dolphin, Nemo en "Sturen naar".

- **Presentatie-afstandsbediening** (gebouwd in 0.2.46, op de emulator getest): volumeknoppen (en knoppen op het scherm) zijn volgende en vorige dia op de computer. Een pointer
  die met de gyroscoop van de telefoon beweegt zolang je de pointerknop ingedrukt houdt: wijzen met de telefoon, een stip op het scherm
  van de computer. Loslaten en de stip is weg.
- **Batterijmeldingen** (gebouwd in 0.2.44, de keten getest met de emulator): een melding op de andere apparaten als een apparaat vol is of bijna leeg (rond 15%). Aan en uit in Instellingen.
- **Media uit tijdens een gesprek** (gebouwd in 0.2.45; computer-in-gesprek alleen op de Mac): zit je in een gesprek (telefoon of call op de computer), dan pauzeert de muziek en video op de
  andere apparaten vanzelf, en na het gesprek gaat hij weer verder als hij liep. Aan en uit in Instellingen.
- **Wifi doorgeven met één tik:** een apparaat in je circle krijgt het wifi-netwerk van een ander apparaat zonder wachtwoord te typen
  (op Android leest Shizuku de opgeslagen netwerken).
- **Telefoon als webcam op de Mac** (Mark heeft nu een Apple Developer-account, 2026-10-29): een camera-extensie (CMIOExtension) in de
  app. Vraagt een Developer ID-certificaat, notarisatie en een overgangsrelease, want de updater vergelijkt de handtekening van de nieuwe
  app met die van de draaiende (`Tandem Signing` wordt Developer ID).
- **Telefoon als webcam op Windows:** een virtuele camera met `MFCreateVirtualCamera` (Windows 11), zodat Zoom, Teams en OBS hem zien.
- **De telefooncamera als bron in OBS** (gebouwd in 0.2.47 als MPEG-TS over UDP in plaats van SRT, nog niet in OBS gezien): Tandem zet het beeld als stream op de eigen computer (`srt://127.0.0.1:...`), in OBS een
  Mediabron met dat adres; een knop "Kopieer OBS-adres". Op Mac, Windows en Linux.

## Horloge: tweede ronde (gekozen door Mark, 2026-11-07), nog te bouwen

Uit een lijst van ideeen koos Mark deze. Zelfde regels als de ronde hieronder: nieuwe berichten achteraan in `Messages.kt`, wat een
computer nodig heeft op Mac, Linux en Windows tegelijk, wat alleen op telefoon en horloge kan in `docs/PARITY.md`.

- **Eigen klok op het horloge**: timer, stopwatch en een stille wekker op de pols, zodat de klok van Google uit kan.
- **Telefoon vergeten**: punt 1 hieronder, met de meting die daar staat.
- **Wekker uitzetten of snoozen vanaf de pols**: als de wekker van de telefoon afgaat. Eerst nakijken of de klok-app van LineageOS
  zijn melding knoppen geeft die een andere app mag indrukken.
- **Inlogcode groot op de pols**: een code uit een sms of melding, groot en met een knop om hem op de computer te plakken.
- **Kaarten en QR-codes**: tickets en klantenkaarten op de telefoon gekozen, op het horloge te tonen zonder verbinding.
- **Cameraknop**: de telefoon opent de camera als die dicht is en maakt meteen een foto; staat de camera al open, dan alleen de foto.
  Met een timer die je op het horloge kiest. Eerst nakijken hoe de camera-app van de telefoon zich laat aansturen.
- **Huidtemperatuur**: per nacht als trend op de pagina Gezondheid, uit de metingen die het horloge al opneemt.
- **Beweegseintje**: een trilling na lang zitten, met uurblokjes op de pagina Gezondheid.
- **Muziek stopt als je slaapt**: punt 5 hieronder.

### Gevraagd door Mark, 2026-11-07 (avond)
- **De horlogemuis als muis van de computer zelf (Bluetooth), af te maken.** Werkt als proef (`HidMouse`): koppelen, verbinden, bewegen
  met de onderarm. Nog: elke computer geeft zijn Bluetooth-adres via de telefoon door, zodat Muis meteen met die computer verbindt; een
  knop "Horloge als muis" op elke computer die het horloge wekt en het muisscherm opent.
- **Geluid mag niet vanzelf naar het horloge.** Na het koppelen als muis zag macOS het horloge als headset (HFP) en stuurde het geluid
  erheen. Het moet een keuze zijn.
- **Het horloge als luidspreker kiezen, vanaf elk apparaat.** Op de Mac via de Bluetooth-koppeling (handsfree-kwaliteit); uitzoeken wat
  er op Windows, Linux en de telefoon kan.
- **Tafelmodus.** De hand op tafel alsof hij een muis vasthoudt, tikken op tafel om te klikken. Links en rechts volgt de onderarm; voor en
  achter is moeilijk, omdat een horloge schuiven slecht meet. Eerst een opname.
- **Knijpen en vasthouden kan het horloge niet voelen**; slepen gaat met de vinger op het scherm.

## Horloge: gekozen functies, uitgewerkt (gekozen door Mark, 2026-11-06), nog te bouwen

Bouwt voort op `claude/horloge-link` (zie `docs/WATCH.md` daar). Het horloge blijft geen lid van de circle: alles naar een computer loopt
via de telefoon, met een eigen schakelaar in Tandem op de telefoon. Nieuwe berichten komen achteraan in `Messages.kt`, oude versies slaan
ze over. Wat een computer nodig heeft, komt op Mac, Linux en Windows tegelijk. Wat alleen op telefoon en horloge kan, krijgt een regel in
`docs/PARITY.md`. Volgorde van bouwen: de stille meting bij punt 1 loopt mee, dan 2, 5, 8 en 3 (na de proef daar), en 1 alleen als de meting goed is. Niet gekozen: goedkeuren
op je pols, presenteren met de kroon, spraaknotitie.

- **1. Telefoon vergeten**
  - Wat: loop je weg zonder telefoon, dan trilt je pols één keer en staat er een kaart met "Laat rinkelen". Die knop laat de telefoon
    rinkelen zodra hij weer in bereik is (`FindDevice`).
  - Het probleem (opmerking van Mark): thuis kan de link ook wegvallen, bijvoorbeeld als de telefoon op een andere verdieping ligt. Met maar een paar
    stappen zou het dan vaak onterecht trillen. Of dit handig genoeg is, weten we pas na een meting.
  - Eerst meten: een week lang alleen op het echte horloge in een logbestand zetten wanneer het zou trillen, zonder te trillen. Mark bekijkt dan welke momenten
    terecht waren. Veel onterecht thuis? Dan niet bouwen.
  - Wanneer (voorstel voor de meting): de link is weg (`onLinkDown` in `WatchLink`) en je zet daarna binnen 5 minuten minstens 200 stappen (`StepTracker`),
    ongeveer 150 m. Rondlopen in huis haalt dat meestal niet. Op de fiets of in de auto zet je geen stappen en merkt het dit dus niet.
  - Niet: tijdens een slaapopname, aan de lader, of als het horloge af is (die toestanden kent het horloge al). Eén seintje per keer weg.
  - Nieuw: alleen op het horloge, geen nieuw bericht. Een schakelaar op het horloge, **standaard uit**.
  - Nog bekijken: of Bluetooth uitzetten op de telefoon vals alarm geeft als je dan gaat lopen. Zo ja, een kort afscheidsbericht van de telefoon.
- **2. Seintje van je computer**
  - Wat: `tandem notify "Render klaar"` op de computer laat je pols trillen, met de naam van de computer en die tekst. Zonder verbonden
    horloge wordt het een gewone melding op de telefoon. Is er geen telefoon bereikbaar, dan is het seintje weg en geeft de opdracht een
    foutcode, zodat een script dat merkt.
  - Waarvoor: DaVinci kan na een render een script starten (op versie 21.1 nakijken), Claude Code met een hook als een sessie op je wacht,
    en elk eigen script.
  - Ingang: Linux en Windows via `tauri_plugin_single_instance`, dat de argumenten al aan de draaiende app geeft. `tandemd` als extra
    commando. Op de Mac een Unix-socket met alleen rechten voor de gebruiker, zoals bij `tandemd`. Bewust geen `tandem://`-adres: dan kan elke website je pols laten trillen.
  - Computerkant gebouwd op `claude/horloge-computer`. Telefoonkant nog te doen.
  - Kern: de bestaande `send_notification` met een eigen app-id. `TandemService.kt` doet nu niets met `TandemEvent.Notification`; daar
    komt de doorgifte naar `WatchNotifications`. Eerst nakijken of de telefoon die meldingen elders verwerkt.
  - Grenzen: tekst hooguit 200 tekens, hooguit één seintje per 10 s per computer, per computer uit te zetten op de telefoon.
  - Pariteit: Android als bron heeft geen opdrachtregel, dat komt als uitzondering in `docs/PARITY.md`.
- **3. Snelknoppen op het horloge**
  - Wat: een tegel met hooguit vier knoppen die je zelf kiest, in Tandem op de telefoon, bij de instellingen van het horloge. De indeling volgt het aantal.
    Keuzes: computer vergrendelen, computer wekken, computer wakker houden, hotspot aan of uit, geluidsstand van de telefoon, telefoon laten rinkelen, stille slaap.
    Standaard de eerste twee, plus hotspot en geluidsstand. Met meer computers kies je er een op het horloge; de laatste keuze blijft staan.
  - Bericht: nieuw `QuickAction` (soort, doel-id) van horloge naar telefoon, die de bestaande telefooncode aanroept (`lock`,
    `setSoundMode`, Wake on LAN, hotspot). Nieuw `QuickState` van telefoon naar horloge: de gekozen knoppen, geluidsstand, hotspot, en per computer of hij kan
    vergrendelen, slaapt of verbonden is.
  - Wat niet kan: de knop is grijs en zegt bij het tikken waarom, zoals overal in Tandem. Elke knop trilt kort als het gelukt is.
  - Schakelaar per computer op de telefoon. Vergrendelen mag nu al van elk gekoppeld apparaat, wekken ook; deze knoppen voegen geen nieuwe macht toe.
  - Vraagt: `androidx.wear.tiles` en `protolayout`, dus akkoord van Mark. Dezelfde knoppen komen ook als scherm in de app, zodat ze ook werken als tegels niet kunnen.
  - **Eerst een proef van een uur op het echte horloge**: een lege tegel. Pas als die op de Pixel Watch 2 verschijnt, wordt de tegel gebouwd.
- **4. Batterijen op de wijzerplaat**: nog niet (besluit van Mark, 2026-11-06). Kan later op de `DeviceBatteries` die al binnenkomen.
- **5. Muziek stopt als je slaapt**
  - Wat: slaap je in, dan pauzeert alles wat speelt: op de telefoon, op verbonden computers en via de telefoon ook Sonos, als dat daar als mediasessie loopt.
  - Wanneer: tijdens een slaapopname, na 25 minuten stil (de drempel van `SleepAutoDetector`), dus niet meteen als je bedtime mode met de hand aanzet.
  - **Hersteld (0.3.26):** bedtime mode pauzeerde de muziek meteen, want `SleepMode(on)` gold als in slaap vallen. Nu heeft `SleepMode` een tweede veld `asleep`: de opname en de stille stand beginnen bij bedtime mode, de pauze en het vergrendelen pas als de detector (25 minuten stil, `AutoSleep`) het horloge laat melden dat je slaapt. Wordt je 's nachts wakker (de detector ziet 8 van 12 minuten beweging) en val je opnieuw in slaap, dan pauzeert het opnieuw. Een nacht die je met de hand start telt als slapen vanaf het begin, zoals eerst. Een oud horloge zonder het veld blijft "slaapt meteen" betekenen, een oude telefoon leest alleen het eerste veld: beide combinaties werken als voorheen. De volgorde staat in `SleepSessionTest`.
  - Bericht: nieuw `Asleep` (id van de nacht) van horloge naar telefoon. `SleepMode` kan dit niet dragen: die wordt na elke verbinding herhaald. Het id zorgt dat het één keer per nacht gebeurt. Was de link weg, dan telt het bericht alleen als het jonger is dan 10 minuten.
  - Telefoon: `WatchMedia` pauzeert de eigen spelers, `sendMediaCommand` die op computers, alleen wat echt speelt.
  - Schakelaars op de telefoon, naast "Stille slaap": "Muziek pauzeren" (standaard uit) en apart "Computers vergrendelen" (standaard uit), want iemand anders kan dan achter de computer zitten. **Gebouwd (0.3.2):** op de pagina van het horloge op de telefoon; de telefoon pauzeert zijn eigen spelers en die van de computers, en vergrendelt de computers die online zijn.
  - **Gebouwd (0.3.2).** De vraag na een nacht (wens van Mark): staat "Muziek pauzeren" uit en speelde er nog minstens 30 minuten muziek nadat je in slaap viel, dan krijg je na het opstaan een melding: "Er speelde muziek door terwijl je sliep. Voortaan vanzelf uitzetten?" Knoppen: "Ja, voortaan", "Nu niet", "Niet meer vragen". "Ja" zet de schakelaar aan. "Nu niet" vraagt pas na een volgende keer opnieuw, hooguit één keer per week. `Asleep` wordt daarvoor altijd gestuurd, ook als de schakelaar uit staat; de telefoon onthoudt alleen of er toen iets speelde.
  - Later: de betere herkenning uit "De hele dag hartslag bijhouden" neemt de drempel van 25 minuten over.
- **8. Muziek op je computer bedienen**
  - Wat: de horloge-player toont ook wat op een computer speelt, met de computernaam erbij. Afspelen, volgende, vorige en de kroon voor het volume werken daar ook.
  - Telefoon: `MediaMirror` krijgt de spelers van computers al binnen (`TandemEvent.MediaPlayers`, `_remote`). `WatchMedia` voegt die samen met de eigen spelers via `tandem_media_visible`, met het apparaat-id vooraan in het speler-id. `perform` stuurt zo'n speler door met `sendMediaCommand`.
  - Volgorde: `PlayerRules` blijft gelden: wat speelt vooraan, hooguit drie spelers. Hoes: `MediaArt` van de computer door `smallCover` (WebP van 152 bij 152, hooguit 6 KB).
  - Kern: `MediaAction` heeft geen volume. Nieuw `VolumeUp` en `VolumeDown`; oudere apparaten lezen dat als `Other`. Mac, Linux en Windows zetten het volume van het systeem.
  - Computerkant gebouwd op `claude/horloge-computer`: Linux en Windows sturen nu hun spelers, alle computers hebben het volume. Nog niet op een echte Linux- of Windows-computer gezien. De hoes ontbreekt daar nog (art 0): MPRIS geeft een adres, Windows een stream. Telefoonkant nog te doen; bekijk wat er in `MediaMirror` achter `share` zit, die instelling blijft gelden.

## Open lijst voor een grote ronde (bijgewerkt 2026-10-09, na versie 0.1.73)

Een regel per punt wat nog open staat, met waar het uitgewerkt is. Elk nieuw verzoek van Mark komt hier bij en in zijn sectie; een punt
gaat eruit zodra het op echte toestellen is gezien. Wat per systeem werkt staat in docs/PARITY.md.

Gedaan en gereleased, nergens op een echt toestel gezien tenzij anders gezegd: Quick Share (0.1.57 tot 0.1.60), koppelen met een
typbare code en uitnodigen vanuit een cirkel (0.1.61, de emulator zag het wel), vegen om te pinnen (emulator), de gedeelde muis
komt terug (0.1.62), deelstatus met stop-icoon, scrollen, Mac-uiterlijk en Wat is er nieuw bij Updates (0.1.64), een SSH-terminal op
Mac, Windows en Linux (0.1.65), de telefoon bedienen vanuit het Windows/Linux-venster en Invoegen vanaf telefoon (0.1.66), geluid van de
telefoon, eigen mappen aanbieden en de mediabediening van het bureaublad op Linux via MPRIS (0.1.67), Windows en Linux (X11) die hun scherm
tonen en bediend worden vanaf Mac, telefoon, Windows en Linux (0.1.69, gebouwd en op de Mac en in CI getest, niet op een echte pc), een terminal
op Android en dropzones op de Mac (0.1.70), bestanden slepen over de rand beide kanten op met landing in het voorste venster of op het
bureaublad (0.1.71, nergens op twee echte computers gezien).

Open, wacht op toegang tot de Linux-pc (Mark regelt dat na de weekreset, SSH met een sleutel van de Mac):
- Alles wat hierboven voor Linux staat nalopen op het echte bureaublad (venster, decoder, instellingen, terminal, MPRIS, geluid).
- De gedeelde muis met Linux als hoofd (gebouwd na 0.1.73 met de InputCapture-portal, nog nooit gezien: of GNOME de vraag toont, of de
  barrieres bij de randen werken, of de snelheid klopt) en voor X11 (XInput2 met grabs, nog niet gebouwd).
- Scherm van de Linux-pc delen (PipeWire en een encoder) en Linux als bediend scherm; een eigen updatepad; Flatpak of AUR.

Open, wacht op een echte Windows-pc: alles van sectie 2 voor Windows (scherm delen vanaf de pc, Windows Graphics Capture en Media
Foundation, hotspot) en alles nalopen.

Open, kan zonder dat die toegang er is, nog niet gedaan:
- Een inlogcode uit een sms vanzelf op het klembord van de andere apparaten (gemeld 2026-11-14, opnieuw 2026-12-27): een oorzaak
  opgelost in 0.3.63, nog niet gezien op Marks telefoon. Zie R-B37.
- Menubalkpaneel en sneltoetsen (gevraagd 2026-10-29): op de Mac in 0.2.33, een kaart met de apparaten, vier vakjes naar keuze en een lijst
  sneltoetsen voor elke functie (Instellingen, Sneltoetsen). Linux en Windows: het trayvenster op dezelfde manier indelen; sneltoetsen in elke app
  vragen daar de plugin global-shortcut van Tauri, die nog niet in de afhankelijkheden zit.
- Bellen als eigen plek in de zijbalk (gevraagd 2026-10-27): Berichten staat sinds 0.2.30 bij Bestanden en Meldingen, bellen zit nog op de
  pagina Berichten (contacten met een belknop). Een rij Bellen met de recente gesprekken van de telefoon vraagt READ_CALL_LOG op Android en
  een nieuw bericht in de core; op Mac, Windows en Linux tegelijk.
- Gasten en familie (gevraagd 2026-10-09): familieleden met de app zonder dat hun klembord bij je binnenkomt. Per apparaat kan dat met de
  schakelaar Klembord (die werkt twee kanten op in de kern: wat jij kopieert gaat er niet heen en wat zij kopieren wordt aan jouw kant
  weggegooid, `session.rs` bij `Msg::Clipboard`). Gebouwd in 0.1.75: een instelling "Nieuwe apparaten beginnen als gast" (kern
  `Settings::guests_by_default`, op Mac, Android, Windows en Linux) die klembord en meldingen uit zet en bestanden eerst laat vragen voor
  apparaten die daarna binnenkomen; wat er al is blijft zoals het was. Nog niet: de keuze "Mijn eigen apparaat" of "Een gast" op het moment
  van koppelen, scherm en bediening voor een gast standaard op "nooit", en de instelling die op al je eigen apparaten tegelijk geldt (nu
  zet je hem op elk apparaat apart). Tweede weg: een eigen cirkel per persoon; Quick Share werkt al tussen cirkels, zonder dat er iets
  automatisch meeloopt.
- Bestanden slepen over de rand: loslaten op de plek van de aanwijzer met een systeemsleep op de ontvanger, en Windows of Linux als hoofd met
  een dropzone (sectie 4); de rest vraagt twee echte computers om uit te proberen. In 0.1.77 stopt de sleep op de Mac bij de rand en toont
  de pill wat er meegaat en dat het is neergezet (gevraagd 2026-10-10: het plaatje bleef op de rand hangen). Een echte systeemsleep tussen twee
  besturingssystemen bestaat niet; onder Wayland is bovendien niet te zien wat er gesleept wordt, dus van Linux als hoofd werkt alleen de randzone.
- Slepen naar een Linux-computer met een plaatje onder de muis (gevraagd 2026-10-10): onder Wayland kan een app geen venster op de plek van de
  muis zetten en geen echte sleep starten, dus er is geen icoon onder de aanwijzer en geen loslaten op een map. Wat er is: de Mac toont wat er
  meegaat (pill) en het bestand komt in Downloads met een melding "Tonen". Een stukje aanwijzer blijft op GNOME zichtbaar aan de rand zolang de muis
  naar een andere computer is (de aanwijzer van het bureaublad is niet te verbergen). Mogelijk met een XWayland-hulpvenster of een GNOME-extensie.
- De vraag om toestemming van de Linux-portals kwam steeds terug (gevraagd 2026-10-10): sinds 0.1.77 heeft elke manier van starten (login, menu,
  terminal) zijn eigen token (`portal.rs`, `launch_identity`). Nog niet gezien of het daarmee weg is; InputCapture op GNOME 50 (versie 1)
  blijft het bij elke start vragen, daar is geen token voor.
- De telefoon als scherm voor de gedeelde muis (gevraagd 2026-10-09, in 0.1.73 nog niet gebouwd): de muis van de Mac gaat over de rand naar de telefoon,
  die een eigen aanwijzer als overlay tekent en klikken, slepen en scrollen afspeelt met de toegankelijkheidsservice die er al is voor het bedienen
  vanaf de Mac (`TandemInput` is hetzelfde bericht). Een Bluetooth-muis aan de telefoon als bron voor andere computers is veel moeilijker: Android
  geeft een app buiten zijn eigen venster geen muisbewegingen.
- Linux onder Wayland (de standaard van Fedora): invoer via de RemoteDesktop-portal en beeld via de ScreenCast-portal werken met een onthouden toestemming (gezien
  op een Fedora 44 met GNOME 50, 2026-10-09). Nog niet gezien: een kijker die dat beeld echt krijgt, en dat alles na een herstart van het bureaublad.
- Scherm delen en bedienen vanaf beide kanten tussen Mac en Linux (en Windows) op echte toestellen nalopen; de code voor beide kanten is er, nooit gezien.
- Android (sectie 5b): de deelstatus ook in de tegels en de melding, Control this Mac nog soepeler (eerst meten op het toestel),
  bellen via de Mac (alleen de melding met opnemen en ophangen; het gespreksgeluid kan niet).
- Mac (sectie 5): het menu Diensten laat alleen zien wat aanstaat kan niet zonder de Info.plist te veranderen; keuze voor Mark.
- Alles op alle systemen (sectie 8): Windows en Linux als host voor het eigen scherm en voor Invoegen vanaf telefoon als bron voor een
  andere computer, geluid van een computer naar een andere computer, de hotspot vanaf de computer.
- Tweede scherm (gevraagd 2026-10-11, gebouwd in 0.1.82, nergens op echte toestellen gezien): vanaf de computer aanvragen met "Scherm uitbreiden naar
  dit apparaat" (Mac en Linux; de telefoon opent het meteen of via een melding), en aanraken op een scherm dat Linux voor de telefoon maakt
  (een sessie met scherm en invoer via de portal, `StreamPlay` in `host.rs`). Te zien op de laptop: of GNOME de gecombineerde vraag toont, of
  een aanraking op de goede plek klikt, en of het scherm alleen-kijken wordt als de desktop de combinatie weigert. Windows als host kan nog niet (virtueel
  beeldschermstuurprogramma).
- Bluetooth tussen computers (gevraagd 2026-10-11, gebouwd in 0.1.82, nooit op twee echte computers gezien): Mac en Linux wachten en zoeken naar elkaar
  (docs/BLUETOOTH.md, "Between computers"). Windows heeft er nog geen code voor (WinRT: `GattServiceProvider` om te wachten, een watcher om te zoeken).
  Ook open: de status van een computer die alleen over Bluetooth bereikbaar is staat nu blauw op Android, Linux en Windows (Mac had het al).
- Gevraagd 2026-10-12 tot 2026-10-14, gebouwd in 0.1.83, nergens op echte toestellen gezien: de melding "kijkt mee" op de Mac wordt niet meer afgesneden
  (de schaduw had geen ruimte in het paneel); op Linux en Windows wordt "Gebruik als tweede scherm" en "Scherm uitbreiden naar dit apparaat" een
  Stop-knop zolang het loopt; de balk van een tweede scherm op Android verdwijnt vanzelf en komt terug met een veeg van de bovenrand; een
  schuifbalk voor de snelheid van de aanwijzer in het trackpadscherm van Android; de aanwijzer van een Windows-pc staat in het beeld dat een
  telefoon ziet (GDI laat hem weg, `draw_pointer` in `winsys/src/imp.rs` tekent hem erin); de Mac heeft een knop "Telefoon als uitvoer" bovenaan de
  pagina van een telefoon; het vinkje in de filtermenu's van Android staat achter de tekst; de hotspot-teksten op Android zeggen computer in plaats
  van Mac; de computer bedienen vanaf de telefoon onder Wayland gaat nu door dezelfde sessie als het beeld (een vraag, klikken op de aanraakplek).
- Melding bij een slechte verbinding (gevraagd 2026-10-12, gebouwd in 0.1.84, nergens gezien): de kern (`judge` in `live/viewer.rs`) zegt
  `MediaQuality` als drie rapporten van een seconde achter elkaar een tiende van de frames kwijt zijn of een pakket 400 ms of meer duurt, en weer
  goed na vijf goede. Mac en Android tonen een melding met de naam, het venster van Linux en Windows een pil over het beeld, en een tweede scherm
  op Linux een bericht in het hoofdvenster. Alleen voor wat deze computer bekijkt; de computer die het beeld maakt krijgt niets te zien.
- Windows: Bluetooth tussen computers, een scherm voor een ander apparaat maken (stuurprogramma voor een virtueel beeldscherm), en alles nalopen op
  een echte Windows-pc (nooit gedaan, zie docs/PARITY.md).
- Tandem in het deelmenu van de Mac (gevraagd 2026-10-20, gebouwd in 0.1.85, niet gezien in Finder): een deelextensie (`macos/ShareExtension`, gebouwd met
  `swiftc` in `scripts/build-macos.sh`, ondertekend met eigen rechten) geeft de bestanden door aan de app met een `tandem://send`-adres, en de app
  vraagt welk apparaat. Het systeem toont hem als deeldienst (`pluginkit`); de gebruiker moet hem mogelijk aanzetten onder Systeeminstellingen,
  Extensies, Delen. Nog niet: tekst en links delen, een regel per apparaat ("Stuur naar Maruks telefoon" kan in het deelmenu niet, daar staat een regel
  per extensie), en het klembord sturen vanuit het Controlecentrum.
- Knoppen in het Controlecentrum van de Mac (gevraagd 2026-10-24, gebouwd in 0.1.88, nog niet in het Controlecentrum gezien): een WidgetKit-extensie
  (`macos/ControlExtension`, een minimaal Xcode-project dat `scripts/build-macos.sh` met `xcodebuild` bouwt, want de metadata van de intents maakt alleen
  Xcode) met Quick Share, Scherm uitbreiden, Gedeelde muis en Telefoon zoeken. De extensie leest wat aan staat uit `control-state.json` (geschreven door
  `ControlBridge`) en doet een druk door `tandem://control?action=...` te openen zonder de app naar voren te halen. Het systeem toont hem als extensie
  (`pluginkit`); toevoegen gaat via Controlecentrum, Bewerken. Nog niet: Klembord sturen en Telefoon als uitvoer als knop, en een keuze van het apparaat
  voor Scherm uitbreiden (nu het laatst gebruikte, anders het eerste dat het kan).
- De kant vinden met geluid (gevraagd 2026-10-24, gebouwd in 0.1.90 en 0.1.91, nergens op echte toestellen gehoord): de computer die plaatst speelt
  links een sweep omhoog en rechts tegelijk een omlaag (`side.rs` in de kern, zoals Sonos bij het afstemmen), het andere apparaat neemt op en vergelijkt
  de opname met beide (een matched filter, geen getraind model: voor een bekend geluid is dat het beste). Belletje en piep zijn eruit: met galm per
  speaker waren die een stuk slechter. Eerst zegt de luisteraar dat de microfoon aan staat, dan pas klinkt het, zacht eerst en harder als het niet goed
  gehoord werd. Zo duurt het ongeveer 2 seconden. De kant gaat naar de gedeelde muis en naar een tweede scherm (Mac, en nu ook Linux: GNOME zet een
  gemaakt scherm rechts, Tandem zet het met `ApplyMonitorsConfig` links als het apparaat links staat, alleen voor die sessie). Bij het eerste tweede
  scherm vraagt de Mac waar het apparaat staat (zoeken, links of rechts, met Onthouden). Een telefoon die bewogen wordt (bewegingssensor, alleen met
  Tandem open) laat de kant opnieuw bepalen. Nog niet: de vraag bij het eerste keer op Linux en Windows, en de Mac zelf heeft geen bewegingssensor
  die een app mag lezen.
  Vanzelf controleren (gevraagd 2026-10-24, gebouwd, nergens op echte toestellen gehoord): met sweeps tussen 18,5 en 20 kHz die je niet hoort, bij een
  tweede scherm dat start, een apparaat dat terugkomt of bewogen is, de Mac die wakker wordt, de muis die er na 5 minuten weer heen gaat en elke 5
  minuten tijdens een tweede scherm (`side_check.rs`, metingen in docs/SIDE.md). Alleen via de eigen speakers, verschuift pas als twee controles na
  elkaar dezelfde andere kant horen, met een toast. Instelling "De kant vanzelf controleren" op de Mac (Muis) en op Linux en Windows. Nog niet: op Windows zien of het geluid gedempt is.
- Wat werkt per apparaat (gevraagd 2026-10-24, gebouwd in 0.1.92, nog niet op echte toestellen gezien): elk apparaat meldt in zijn status welke
  functies klaarstaan en wat er anders mist (`Feature` in de kern: id, klaar, naam, waarom, pagina), in zijn eigen taal. Mac: bedienen en gedeelde muis
  (Toegankelijkheid), scherm (Schermopname, of herstart nodig), mediaknoppen (Automatisering voor Spotify en Muziek, gevraagd zonder vraag aan de persoon
  met `AEDeterminePermissionToAutomateTarget`), meldingen, microfoon, Bluetooth. Android: bedienen (toegankelijkheidsdienst), meldingen en muziek
  (meldingstoegang), gesprekken, bestanden, camera, microfoon, achtergrond (batterij), Bluetooth, eigen meldingen. Linux en Windows: bedienen, scherm,
  microfoon, Bluetooth (Linux). Een knop "Open op <apparaat>" stuurt `OpenSettings`: de Mac opent de goede pagina van Systeeminstellingen (of stelt de
  vraag van macOS als die nog nooit gesteld is), Android opent de pagina direct met Tandem in beeld en anders via een melding om op te tikken, Linux opent
  GNOME- of KDE-instellingen, Windows `ms-settings:`. Overzicht "Wat werkt" in de instellingen van alle apps, een melding op de apparaatpagina, de
  mediaknoppen op Android grijs met uitleg als de Mac ze niet mag bedienen, en de rij Mac bedienen op Android toont wat er mist met de knop.
  Nog niet: meer knoppen elders grijs maken op basis hiervan (bijvoorbeeld Telefoon bedienen op de Mac), en Windows-meldingen en microfoonprivacy meten.
- Geluid bij scherm bekijken en bedienen (gevraagd 2026-10-24, gebouwd in 0.1.96, nog niet op echte toestellen gehoord): de kijker vraagt het geluid
  op met `SoundRequest` als de instelling op "hierheen" staat, of na een vraag als er een koptelefoon in zit (Bluetooth, de aansluiting of USB; met
  "Altijd hier"). De bron stuurt het zoals een telefoon zijn geluid stuurt (stroom 9) en stopt als de schermsessie eindigt. Mac: de bestaande opname
  van het systeemgeluid (Telefoon als uitvoer). Linux: `parec` van de monitor van de standaarduitvoer, anders GStreamer `pulsesrc`. Windows: loopback
  van cpal. Android: delen met `SoundShareService`, met de vraag van Android erbij (direct met Tandem in beeld, anders via een melding). Elke kijker
  speelt het af, ook als geluid van een telefoon uit staat. Nog niet: de vraag van Android overslaan met de projectie van het scherm dat al gedeeld wordt,
  en een koptelefoon herkennen op Windows.
- Elk apparaat moet de geluidsuitvoer van elk ander kunnen zijn (gevraagd 2026-10-24, gebouwd, alleen gecompileerd en nergens gehoord): op de pagina
  van elk apparaat dat geluid afspeelt (`audio.play`, nu ook Android, Linux en Windows; `audio.send` zegt dat een apparaat zijn eigen geluid kan sturen)
  staat een knop: Mac "Gebruik als speaker" bij een computer (en Telefoon als uitvoer zoals al), Linux en Windows "Gebruik als speaker", Android "Stuur
  het geluid van deze telefoon naar". Een druk stopt het weer. Een zender heeft een uitvoer tegelijk (een nieuwe neemt de plaats in), een speler speelt
  er meer tegelijk (Mac een audio-engine per zender, Android een `AudioTrack` per zender onder een audiofocus en een melding, Linux en Windows een
  cpal-stroom per zender; het systeem mengt). Opnemen: Mac de tap, nu zonder Tandem zelf (geen echo, en het geluid van anderen blijft hoorbaar als de Mac
  stil staat); Linux `parec` of GStreamer van de monitor; Windows WASAPI-loopback; Android de playback capture met `excludeUid` van Tandem. Stil bij de
  zender: alleen de Mac (de tap dempt). Linux, Windows en Android spelen door, met die mededeling bij het starten. Een apparaat speelt en stuurt nooit
  tegelijk met hetzelfde andere apparaat, dus een stop zegt altijd wat hij beëindigt; een nee van de speler komt bij de zender als melding met de reden.
  Geen nieuw bericht in het protocol. Nog niet: stil maken op Linux (een null-sink), Windows en Android; een kring van drie apparaten via Linux of Windows
  kan rondzingen.
- Alleen Engels in de release-teksten op GitHub en in de update-melding van de apps (gevraagd 2026-10-24, gedaan in 0.1.95 en de README).
- Linux: Bijwerken en herstarten herstart niet, en het lettertype oogt van boven ingedrukt (gevraagd 2026-10-24, gedaan in 0.1.95: de nieuwe versie
  start pas als de oude weg is, en de app gebruikt Google Sans Flex zoals Android).
- Een bestand over de rand slepen en neerzetten waar de aanwijzer is, ook in een veld op een website (gevraagd 2026-10-24). Gedaan in 0.1.97: na het
  neerzetten gaat op Linux en Windows de map open met het bestand geselecteerd. Gedaan in 0.1.99 voor de Mac als ontvanger (`DragCarrier`): het bestand
  hangt als icoon onder de aanwijzer (een klein paneel precies onder de punt), en de volgende klik, van de eigen muis of doorgegeven door de computer die
  de muis deelt, landt op dat paneel en begint een echte systeemsleep; loslaten zet het neer in elk veld of elke app die bestanden neemt. Escape of 30
  seconden niets: de map zoals voorheen. Nog nergens gezien. Niet mogelijk: Linux als ontvanger onder Wayland (een app kan geen sleep beginnen zonder
  klik op zijn eigen venster en geen venster onder de aanwijzer zetten), daar blijft het de map. Windows als ontvanger kan op dezelfde manier als de Mac
  (een klein venster onder de aanwijzer en `DoDragDrop`), nog niet gebouwd.
- Mac: na een update mocht Tandem niet meer op het lokale netwerk (gezien 2026-10-24 na 0.1.97: "No route to host" naar Linux en telefoon in het
  systeemlogboek, Linux en Mac vonden elkaar niet). Oplossing voor de persoon: Privacy en beveiliging, Lokaal netwerk, Tandem uit en aan. Te doen: het
  herkennen in de app (een `NWBrowser` op `_tandem._udp` die wacht met `kDNSServiceErr_PolicyDenied`) en het zeggen, in Wat werkt en als melding, met een
  knop naar die pagina; en uitzoeken waarom het bij een update wegvalt. Vermoeden: zonder Team ID kent macOS de app aan de UUID's van zijn programma's (de
  hoofdapp en de twee extensies, `com.apple.networkextension.uuidcache.plist`), en die zijn bij elke build nieuw. Mogelijke oplossing: een vaste LC_UUID
  in de build zetten (gevolg: de berichten in het systeemlogboek kunnen verkeerd gelezen worden), of telkens na een update zelf vragen. Gedaan in
  0.2.0: `LocalNetwork` herkent het met een `NWBrowser` en toont een glazen melding met Open Instellingen, en Wat werkt zegt het (functie `network`).
  Nog open: de vaste LC_UUID, als het na de volgende update weer gebeurt.
- Android: een tegel in de snelle instellingen om de muis van een computer te ontvangen aan en uit te zetten, zoals op de Mac (gevraagd 2026-10-24,
  gebouwd in 0.2.0: `PointerTileService`). De telefoon meldt de functie `pointer` (de schakelaar of de toegankelijkheidsdienst), en de Mac zegt bij
  een terugkaatsende aanwijzer wat er uit staat en opent die instelling op de telefoon, hooguit eens per tien minuten.
- Windows en Linux: dezelfde snelle knoppen als het Controlecentrum van de Mac (Quick Share, Scherm uitbreiden, Gedeelde muis, Telefoon zoeken), gevraagd
  2026-10-24. Windows 11 laat apps niets aan de snelle instellingen toevoegen: het menu van het pictogram in het systeemvak en een jumplist. Linux: GNOME
  alleen met een extensie van GNOME Shell (Quick Settings), KDE met een plasmoid; anders het menu van het pictogram. Gedaan in 0.2.1: het menu van het
  pictogram heeft Quick Share, Gedeelde muis (aan en uit, de opstelling blijft), Mijn scherm uitbreiden naar (per apparaat, met een vinkje als het loopt) en
  Telefoon zoeken (per telefoon); het menu wordt opnieuw gemaakt als de apparaten veranderen. Nog niet: een echte tegel in GNOME of KDE.
- Uitbreiden van de Mac naar Linux (gevraagd 2026-10-24, gebouwd in 0.2.1 door een agent met metingen op de laptop over SSH): de Linux-app vroeg 3840x2400
  (GTK meldt 1920x1200 bij schaal 2) terwijl het paneel 2560x1600 is bij 133%; de Mac maakte 3642x2276 en haalde daarbij maar 41 tot 45 beelden per seconde.
  Nu stuurt de kijker zijn echte pixels en zijn logische maat (`logical_width`, `logical_height` in het verzoek), maakt de Mac een hiDPI-scherm van die
  logische maat en stuurt het in de echte pixels (2560x1600 haalt 60 fps). De speler op Linux hield elk beeld 85 tot 90 ms vast (een draad per beeld
  in `avdec_h264`, `h264parse` die op het volgende beeld wacht, een wachtrij die bytes weggooide); nu 6 ms, en het laatste beeld van een beweging 5 ms in
  plaats van 522. In de kern werden beelden die hun sleutelbeeld inhaalden weggegooid (bevriezen aan het begin); die worden nu bewaard. Gemeten maar niet
  op te lossen in code: de wifi van de laptop haperde (energiebesparing aan, pieken tot 128 ms), uit te zetten met NetworkManager `802-11-wireless.powersave 2`.
  Hardware-decoderen op de laptop kan niet zonder RPM Fusion (`mesa-va-drivers-freeworld`); software is 4,6 ms per beeld bij 2560x1600. Nog niet gezien op
  de echte toestellen: of het beeld precies 1:1 staat, en de soepelheid. Gewone kijkvensters op Linux gebruiken nog het JPEG-pad met een maximum van 1280.
  In 0.2.2 voor elke Linux-laptop (gevraagd 2026-10-24, "beste compatibiliteit"): `decoder_probe.rs` probeert bij de start elke H.264-decoder die er is
  (VA-API nieuw en oud, V4L2 voor ARM, avdec, openh264, en de NVIDIA-kaart alleen als niets anders werkt) met 40 zelfgemaakte beelden in het tempo van een
  scherm, kiest de snelste (hardware als die binnen 3 ms zit) en bewaart dat in `~/.cache/tandem/decoder.txt` tot GStreamer verandert. Op de laptop van Mark
  met dezelfde meting: avdec_h264 2,9 ms, openh264dec 37 ms, nvh264dec 101 ms. `TANDEM_DISPLAY_DECODER` gaat nog steeds voor.
- Twee tweede schermen tegelijk vanaf de Mac (gevraagd 2026-10-24: Linux links en Android rechts): gebouwd, `ScreenHost` houdt een lijst van sessies,
  elk met eigen scherm, opname, encoder en bitrate, tot vier extra schermen naast het ene dat het eigen scherm toont; de balk toont ze allemaal met een
  Stop per apparaat (zie SCREEN.md). Bewezen met bouwen en een kerntest (`two_devices_each_have_a_second_screen_at_once_and_stop_on_their_own`). Nog
  te zien op echte toestellen: twee schermen links en rechts op hun plek, de balk met twee rijen, het ene stoppen terwijl het andere doorgaat. De vraag
  "verhuizen" komt nu pas bij het vijfde extra scherm. Nog niet: dezelfde vraag op het apparaat dat "bezet" te horen krijgt (`take_over`).
- Scherm uitbreiden naar Android ook staand (gevraagd 2026-10-24): gebouwd. Een Mac of Linux die `screen.extend.turn` meldt draait het extra scherm
  mee met de telefoon, binnen dezelfde sessie (`MediaResize`, zonder nieuwe vraag); de Mac draait het scherm van software op zijn plek met zijn
  vensters (`applySettings:`, gezien op de echte Mac met `TANDEM_DEBUG_VDISPLAY=2340x1080:turn`), Linux maakt de monitor opnieuw in de nieuwe vorm.
  Oudere computers houden het liggend. Nog te zien op echte toestellen: draaien met een Mac en met de Linux, de vensters en de kant (zie SCREEN.md).
- De muis bij bedienen van de Linux vanaf de Mac staat niet op dezelfde plek als op de Linux (gezien 2026-10-24). De code rekent in theorie goed (Mutter
  deelt de plek op de stream door de schaal), dus eerst meten: sinds 0.2.3 schrijft de Linux bij het begin van een sessie de maat en plaats van de stream,
  de schermen met hun schaal en welke invoer gebruikt wordt (`screen with input:` en `screen for ...:` in tandem.log). Vragen: verschuift het meer naar
  rechtsonder, of loopt het alleen achter?
- AirDrop op de telefoon (gevraagd 2026-10-24): niet te bouwen in Tandem. Een tweede AirDrop-naam op de Mac kan alleen met een namaak (OpenDrop, AWDL),
  en AirDrop op Android zit sinds 2026 in Google's Quick Share zelf, per fabrikant ingebouwd in de wifi-firmware (Pixel 10, Samsung S24 en S25, OnePlus,
  Oppo, Honor, Xiaomi), zonder toegang voor andere apps. Shizuku komt niet bij de firmware; root alleen met een losse wifistick. Doorsturen via de Mac
  wil Mark niet.
- Het Apple-ecosysteem op alle apparaten: wat nog mist (gevraagd 2026-10-24, het doel van Mark). Op volgorde van wat het meeste geeft:
  1. Handoff: geschrapt door Mark (2026-10-24), de browser doet dit al.
  2. Berichten op de computer: gebouwd (2026-10-24). Een pagina Berichten op Mac, Linux en Windows met de sms-gesprekken van de telefoon, live,
     sturen vanaf de telefoon en een nieuw bericht aan een contact; per computer aan of uit op de telefoon. Groepsgesprekken en MMS sturen nog niet.
  3. Klembord met plaatjes en bestanden, niet alleen tekst. Haalbaar.
  4. Wifi delen: gebouwd (2026-10-24), omgebouwd (2026-10-27). Elk apparaat meldt zijn netwerk. Een apparaat zonder enig netwerk vraagt
     "De wifi van X gebruiken?" voor een netwerk dat het nog niet kent; dat ja is de enige vraag, de ander geeft het wachtwoord, ook over
     Bluetooth. Wifi delen op de pagina van een apparaat, ook tussen computers. Van telefoon naar computer met Shizuku (de shell leest
     opgeslagen netwerken); zonder Shizuku meldt de telefoon zijn netwerk als `locked` en biedt niemand het aan.
  5. Foto's van de telefoon vanzelf op de computer, zoals iCloud-foto's maar lokaal (schermafbeeldingen gaan al). Haalbaar.
  6. Goedkeuren met de telefoon: geschrapt door Mark (2026-10-24), ziet het nut niet.
  7. De computer laten piepen en zien waar hij is vanaf de telefoon (Find My voor laptops), met het netwerk waar hij laatst was. Het geluid komt uit
     de eigen systeemgeluiden van elk apparaat en is in de instellingen te kiezen (Mac `/System/Library/Sounds`, Linux het geluidsthema, Windows
     `C:\Windows\Media`, Android de kiezer van het systeem). Gekozen door Mark. Gebouwd (2026-10-24): Speel geluid af op de pagina van elke
     computer met laatst gezien en wifinaam (`Ring`, `Ringing`, cap `ring`, `seen.cbor`), nog niet op echte toestellen geprobeerd.
  8. Focus en Niet storen gelijk op alle apparaten. Gebouwd (2026-10-24, op de Android-emulator gezien, niet op echte toestellen): Android een eigen
     modus "Focus van <apparaat>", Linux GNOME en KDE, Windows alleen lezen, Mac lezen en zetten met de eigen opdracht Tandem Focus (één klik, vraagt iCloud).
  9. Een tablet met pen als tekentablet voor de Mac (druk en kanteling, zoals de Apple Pencil bij Sidecar). Haalbaar met de invoer van een tweede scherm.
  10. Bellen met het geluid op de computer (microfoon en luidspreker van de Mac). Via Bluetooth kan het op de Mac niet (getest op 2026-11-04: de handsfree-verbinding komt
      op, macOS weigert het spraakkanaal, zie `docs/PARITY.md`). De weg via de telefoon zelf (de systeem-API's voor het afvangen van gespreksgeluid, met de rechten van de
      shell via Shizuku) is niet gebouwd: de agent die het zou bouwen stopte (2026-10-24) omdat een veiligheidscontrole het afvangen van het
      geluid van een gesprek met geleende rechten tegenhield. Wat wel kan zonder die weg: Linux als Bluetooth-headset van de telefoon (PipeWire
      met de rol `hfp_hf`) en Windows via Telefoonkoppeling. Nog uit te zoeken of Tandem dat op Linux kan aanzetten.
  11. AirDrop zelf: niet te bouwen (zie het punt over AirDrop hierboven).
- Slepen over de rand zonder vak (gevraagd 2026-10-24: "dat sleep vak is lelijk", de muis bleef haken aan de rand van Linux). Gedaan in 0.2.8:
  het vak op de Mac is weg; op Linux vangt een onzichtbare strook van de X-server (ook onder Wayland, getest op GNOME 50) wat er tegen de rand
  wordt gesleept zolang de knop ingedrukt is, en leest het bestand al tijdens het slepen; de sleep daar wordt afgebroken, de muis gaat met de
  knop nog ingedrukt terug naar de Mac en daar begint een echte sleep, zodat je loslaat waar je wilt. Windows doet hetzelfde met een venster
  van twee punten breed. Op Linux zelf loslaten in een websiteveld kan niet: GNOME breekt een sleep af die een app zelf begint (getest). De
  map naar voren halen mag een app op GNOME ook niet (getest), daarom na een sleep een melding met "Toon in map" die dat wel mag.
- Een kaartje onder de aanwijzer op Linux na slepen van de Mac (gevraagd 2026-10-24). Gebouwd (`dragcard.rs` in de app en in winsys): de
  bestanden landen in Downloads zoals voorheen, met de melding, en onder de aanwijzer staat 6 seconden een kaartje met een plaatje van het
  bestand (bij meer een stapel met het aantal). Wie het kaartje pakt sleept de bestanden verder, naar een map, een mail of een websiteveld;
  losgelaten waar niets ze neemt glijdt het terug. Het is een X-venster (XWayland) en de sleep is XDND, met een druk van de persoon zelf, zodat
  GNOME hem mag doorgeven aan Wayland-vensters. Op een X-server in een container getest met een GTK-venster als doel; op GNOME nog nooit gezien.
  Het logboek schrijft elke stap met `dragcard:` ervoor.
- Sturen met Tandem vanuit de bestandsbeheerder op Linux en Windows, zoals de deelknop op de Mac (gevraagd 2026-10-24). Gebouwd (`sendwith.rs`):
  Bestanden krijgt met `nautilus-python` een eigen regel met de apparaten die nu bereikbaar zijn (anders onder Scripts), Dolphin een servicemenu,
  Nemo acties, Windows een snelkoppeling per apparaat in "Sturen naar". Een schakelaar in Instellingen, Bestanden haalt het weer weg. Thunar niet
  (dat zou de eigen instellingen van Thunar aanpassen). Bestanden laadt een nieuwe extensie pas na `nautilus -q` of opnieuw inloggen.
- Stand 2026-10-24 avond (sessielimiet), open:
  - Berichten en Focus zijn samengevoegd in 0.2.10 (nog niet op echte toestellen gezien).
  - Windows: loslaten op de plek zelf is aangesloten in 0.2.10 (`dragsource.rs` vanuit `drag.rs`), niet op een echte pc gezien. Gaat de
    muis met de knop nog vast terug naar de Mac, dan breekt Tandem de sleep af en gooit het bestand weg.
  - Scrollen op Android (universele muis en het telefoonvenster op de Mac): in 0.2.10 loopt de vinger met de afgevlakte snelheid van het
    trackpad mee en haalt hij in wat achterloopt, in plaats van per stapje te springen. Nog meten op de Xperia.
  - Linux als hoofdcomputer: de muis van Linux gaat niet naar de Mac (gezien 2026-10-24). In de sessie sinds 15:03 heeft GNOME de barrière
    nooit meer gemeld, ook niet voor de muis van de Mac. Sinds 0.2.10 schrijft `inputcapture` de schermen en lijnen van de barrières in het
    logboek; na het bijwerken eerst opnieuw proberen en dan dat logboek lezen. Daarna: slepen vanaf Linux als hoofd met dezelfde
    onzichtbare strook (die moet er dan altijd zijn aan de kant van de buur, de knop van Linux zelf is onder Wayland niet te zien).
- Nieuwe wensen van Mark (2026-10-24 avond):
  - Scherm uitbreiden van Mac naar Linux heeft de verhouding van de Mac, niet schermvullend op Linux. Linux vraagt wel zijn eigen maat
    (2560x1600 pixels, 1920x1200 logisch). Sinds 0.2.11 schrijft de Mac de gevraagde en echte maat in `pointer-share.log`, en haalt hij
    een extra scherm uit een spiegelset (macOS onthoudt een scherm aan zijn serienummer, ook als spiegel).
  - Scherm uitbreiden naar Android ook staand, en het volgt de draaiing van de telefoon (gebouwd, zie hierboven).
  - Bij elk uitbreiden en elke keer dat de muis overgaat even controleren aan welke kant een apparaat staat (zonder hoorbare piep, als dat
    kan).
  - De zoekbalk van Bestanden gelijk aan die van Klembord.
  - Elk apparaat moet de geluidsuitvoer van elk ander kunnen zijn, niet alleen een telefoon voor de Mac (gebouwd, zie hierboven).
  - Een telefoon die uit stond: de muis zegt één keer dat hij weg is en daarna niets meer (ongeveer 10 minuten). Op de achtergrond blijven
    proberen en de muis laten doorgaan zodra hij er weer is, zonder meldingen.
  - Onderzocht: de Mac wakker maken of gebruiken met de klep dicht (in de tas). Uitkomst: in een tas op batterij lukt wakker maken niet
    betrouwbaar (`womp` staat op batterij uit, na standby slaapt hij diep). Thuis aan de lader met een Apple TV of HomePod als Sleep Proxy
    wel. Klep dicht en wakker blijven kan alleen met beheerdersrechten (`pmset disablesleep`), riskant door warmte in een tas. Mark wil
    geen kaartje over wakker maken (2026-10-24). Klep dicht wakker houden pas als laatste, alleen aan te zetten, met timer en uit bij warmte
    of lage batterij.
  - Onderzocht: NFC zoals NameDrop. Android Beam is weg sinds Android 14, iPhone laat apps geen NFC delen. Kan alleen tussen twee
    Android-telefoons met Tandem of met een NFC-sticker op een laptop. Mark wil allebei niet (2026-10-24), van de lijst.
  - Onderzocht: Android laten doen alsof hij een iPhone is (voor wakker maken, NameDrop, AirDrop). Niet haalbaar: Continuity gebruikt
    sleutels die via iCloud tussen apparaten van hetzelfde account gaan, AirDrop heeft AWDL nodig (een wifi-modus die Android niet
    heeft), en Apple blokkeerde Beeper Mini binnen twee dagen. Tandem doet klembord, bestanden en meldingen al met een eigen protocol.
  - De hover van de knoppen hapert.
- Het geluid van telefoongesprekken (praten via de microfoon en speakers van een computer) valt buiten Tandem (besloten 2026-10-25). Tandem
  doet alles rond een gesprek: het belscherm, opnemen, weigeren, ophangen, bellen en contacten zoeken. Op Windows doet Phone Link het
  geluid, op Linux kan de laptop via de Bluetooth-instellingen van GNOME zelf de headset van de telefoon zijn, los van Tandem.
- Later, als Mark een betaalde Apple Developer-account neemt (gezegd 2026-10-25): de telefoon als webcam op de Mac (een camera-extensie
  vraagt een Developer ID), notarisatie zodat "Toch openen" bij de eerste installatie weg is, de Focus-status van macOS lezen zonder de
  snelkoppeling in Opdrachten (en dus zonder iCloud), en meldingen als echte communicatiemeldingen. Webcam op Linux en Windows nu al bouwen.
- Webcam op Linux gebouwd (2026-10-25, `webcam_start` in `live.rs`): de knop "Gebruik als webcam" op de pagina van de telefoon vraagt de
  voorcamera, GStreamer draait het beeld rechtop en geeft het aan PipeWire als bron met de rol camera ("Pixel 9 (Tandem)"). Een PipeWire-bron
  van GStreamer stopt als de laatste app de camera loslaat; Tandem start hem dan opnieuw. In een container met PipeWire 1.4 en WirePlumber 0.5
  gelezen zoals een browser dat doet (staand beeld, juiste maat). PipeWire 0.3.65 (Debian 12) crasht erop. Windows nog niet (`MFCreateVirtualCamera`).
- Nog te controleren op echte toestellen: sectie 0.

## 0. Eerst op echte toestellen bekijken (kost weinig, voorkomt bouwen op zand)

- **Android: knoppen onderin doen niets na koppelen via een link** (gevonden 2026-11-05): een `tandem://`-link opende een tweede
  `MainActivity` bovenop de eerste. Daarna deden de tabs onderin soms niets en kwam bij een tweede tik alleen het toetsenbord omhoog,
  tot de app opnieuw startte. Op de emulator bij 4 van de 8 pogingen, afhankelijk van de timing. Opgelost met
  `launchMode="singleTask"`: 0 van de 10 pogingen, en je komt na het koppelen terug waar je was. Staat op `main` voor de volgende versie.
  Nog zien op de echte telefoon: koppelen door een QR-code te scannen met de camera-app, en een link uit een andere app openen.
- Je Mac bedienen vanuit Android, van begin tot eind (Schermopname en Toegankelijkheid, herstart na
  toestemming, prompt op de Mac, aanraken, slepen, scrollen, opnieuw verbinden).
- Telefoonscherm en telefooncamera in een Mac-venster (toestemmingsdialoog van Android, de encoder
  op de Xperia, SPS en PPS komen apart bij sommige encoders).
- Invoegen vanaf je telefoon: de documentscanner van Google op een echte telefoon.
- Android Bestanden-app met de Mac en pc erin (DocumentsProvider is nooit live gedraaid).
- Klembordpaneel op de Mac: sneltoets, plakken in de app ervoor, uiterlijk van het glas.
- Mac Bestanden: vasthouden en slepen om te selecteren, vinkjes, zoeken, filter.
- Android: Trackpad-pagina, hotspotkaart met maanden en de dagkeuze, Uiterlijk en taal.
- Hold-to-drag en snelheid op de Xperia afstellen, golvende zoekbalk (efficientie opnieuw meten).
- Updatebanner op Android overlapt de paginakoppen.

- Gedaan in 0.1.40 en 0.1.41, nog niet op echte toestellen gezien: de kaart Deze Mac bedienen met stappen, de
  twee-vingers-rechtsklik, de verbonden knoppen in de weergave, het Android-scherm dat bijblijft op de Mac
  (de encoder herhaalt het beeld elke 100 ms en een wachter vraagt een keyframe als er 0,7 s niets uitkomt), de Android-toegankelijkheidsservice voor het bedienen
  van de telefoon vanaf de Mac (tikken, slepen, scrollen, typen, rechterknop is Terug), de kortere deelmelding.
  De Android-weergave is wel getest op een emulator tegen een nagebootste Mac (`tandemd --pretend-screen`): het beeld speelt,
  een tik is een klik, slepen beweegt de aanwijzer.
- Vraag aan Mark: welke knoppen onderin het venster van de telefoon op de Mac werken niet? (Alle knoppen staan in
  `Live/LiveView.swift`, bij het kopieren en draaien is het beeld nodig.)
- Windows Rust-job in CI viel eenmaal om op `the_picture_comes_back_tagged_with_the_request` (tijdgevoelig, 20 s time-out):
  bij herhaling stabieler maken.

## 1. Audio van de telefoon naar de Mac (gebouwd in 0.1.42, nog niet op echte toestellen gehoord)

- Android: `SoundShareService` en `SoundShareActivity` (AudioPlaybackCapture, toestemming voor opnemen en de vraag van het
  systeem, elke keer), een rij op de apparaatpagina van een Mac die `audio.play` meldt.
- Mac: `PhoneSound` met een buffer (`SoundRing`, zelftest `TANDEM_DEBUG_SOUNDRING=1`), een audio-engine, een schakelaar en een
  keuze voor vertraging in Instellingen. Zie docs/MUSIC_AND_SOUND.md.
- Te controleren op de Xperia en de Mac: hoort het geluid er, hoe groot is de vertraging, welke apps blijven stil omdat ze
  opname niet toestaan, wat doet de stilte bij een netwerkhapering.
- Nog niet: Opus of een andere codec voor een slecht netwerk, geluid van de telefoon naar Windows.

## 2. Windows (experimentele Tauri-app)

Volgorde, van goedkoop naar duur:
1. Venster met het telefoonscherm en de telefooncamera: gebouwd in 0.1.43 (`windows/src-tauri/src/live.rs`, `windows/ui/live.html`,
   decoderen met WebCodecs). De decoder is in een browser geprobeerd met een opname, het geheel nog niet op een echte pc.
   Nog niet: een aanbod vanaf de telefoon (`MediaOffered`), bedienen van de telefoon vanuit Windows, de pc melden als kijker.
2. De pc bedienen vanuit Android: Windows.Graphics.Capture, Media Foundation H.264, invoer met SendInput.
3. Klembordgeschiedenis, de nieuwe bestandenpagina (zoeken, selecteren), klik op een melding opent de app.
4. Invoegen vanaf je telefoon (ontvangen en plakken), geluid van de telefoon, hotspot en Bluetooth
   voor zover Windows dat toelaat.
Alles in CI testen (de app laat zich alleen daar bouwen) en op de laptop van Mark laten proberen.

## 3. Linux

- Gedaan in 0.1.46 (experimenteel, nog niet op een echt Linux-bureaublad gezien): de app van Windows gebouwd op Ubuntu als
  .deb en AppImage (`scripts/build-linux-app.sh`, `.github/workflows/linux.yml`, de release `linux-preview` en een job `linux-app`
  in de releaseworkflow). Het systeem meldt zich als Linux, de batterij komt uit `/sys/class/power_supply`, updates van
  Windows staan uit.
- Nog niet: mediabediening via MPRIS (de muziek van de telefoon in de mediabediening van het bureaublad), luisteren naar het
  klembord zonder te pollen, de invoer op Wayland (enigo werkt vooral op X11; sinds 0.1.61 is de schakelaar grijs met uitleg
  onder Wayland, echte invoer vraagt libei en een toestemmingsvenster), een eigen updatepad, een pakket voor Flatpak of de AUR.
- 0.1.61: eigen vensterbalk, ronde knoppen in het livevenster, een eigen H.264-decoder (`video.rs`, OpenH264 en JPEG) omdat
  WebKitGTK waarschijnlijk geen WebCodecs heeft, woorden per systeem. Allemaal alleen op een Mac en in CI gezien.
- **Toegang tot de Linux-computer van de gebruiker (genoemd 2026-10-05, nog niet gedaan):** met SSH vanaf de Mac (de gebruiker zet
  sshd aan en zet zelf een sleutel van de Mac in `authorized_keys`) kan ik de app daar draaien, logs lezen en schermafbeeldingen
  nemen (Wayland: `grim` of de portal, X11: `scrot`). Dan kan alles voor Linux echt nagelopen worden.
- Daarna: je Linux-computer bedienen vanuit Android (schermopname via PipeWire en een encoder).

## 4. Muis en toetsenbord over computers

- Onderzoek en ontwerp staan in docs/INPUT_SHARING.md (Input Leap, lan-mouse, Universal Control). In de kern staat het bericht
  `PointerShareMsg` en de rekenlogica (`pointer_share.rs`) met tests.
- Gedaan, nog niet op echte computers naast elkaar gezien: de Mac als hoofd en bestuurd (0.1.49), Windows bestuurd (0.1.50),
  Windows als hoofd met hooks (0.1.51). Instellingen en een toets om terug te halen staan op Mac en Windows.
- Nog niet: Linux (zien van invoer via libei of evdev, afspelen via libei of XTest), een gedeeld klembord bij de overgang,
  ketens van meer dan twee computers, toetsvertaling voor andere indelingen dan US.
- Gedaan in 0.1.71 (beide kanten): de computer die de aanwijzer van een andere gebruikt krijgt aan de rand waar die zit een dropzone (Mac `EdgeDrop`, Windows en Linux `edge.rs`), en een computer die de aanwijzer deelt krijgt bestanden met de herkomst `Drag` zonder vragen en zet ze neer (Finder-venster of bureaublad, `DragLanding`, `drag.rs`). Nog niet: echt loslaten op de plek van de aanwijzer met een systeemsleep op de ontvanger (op het scherm waar de aanwijzer staat), en Windows of Linux als hoofd met een dropzone.
- Gedaan in 0.1.70 voor de Mac als hoofd: tijdens het slepen van bestanden verschijnt aan de rand waar een buurcomputer staat een dropzone (`EdgeDrop.swift`) met zijn naam; loslaten erop stuurt de bestanden. Niet gedaan: de andere kant op (van de buurcomputer naar de Mac), loslaten op de plek van de aanwijzer op het andere scherm, en Windows of Linux als hoofd. Nooit op twee echte computers gezien.
- **Bestanden slepen over de rand (gevraagd 2026-10-05):** als de muis naar een andere computer is gegaan moet je een bestand
  van het ene scherm naar het andere kunnen slepen, zonder haperen, zoals een Mac dat met Universal Control kan, en tussen alle
  systemen (Mac, Windows, Linux, later Android). Ontwerp: bij het slepen van een bestand (muisknop ingedrukt met een
  bestandsarkering) over de rand meldt de bron aan de ontvanger "slepen begonnen" met de bestandslijst (naam, grootte, soort),
  de ontvanger toont een sleepaanwijzing onder de muis (bestanden zijn dan nog niet gekopieerd), en bij loslaten haalt de
  ontvanger de bestanden op via de bestaande overdracht (pull) en zet ze waar de muis losliet (map in Finder of Verkenner, anders
  de downloadmap). Per systeem: Mac `NSDraggingSession` en `NSPasteboard` (bron lezen met een sleep-monitor, doel met een
  eigen `NSDraggingDestination` of door een echte sleep te starten met `beginDraggingSession` op een onzichtbaar venster onder de
  muis), Windows OLE `IDropSource` en `IDropTarget` met `DoDragDrop`, Linux X11 XDND en Wayland `wl_data_device` (op Wayland
  alleen vanuit een eigen venster). Het lastige is de bron: een andere app begint de sleep, dus de app moet de sleep zien
  zonder hem te onderbreken. Wat al kan helpen: de gedeelde-muis-gebeurtenissen (`PointerShareMsg`) en het ophalen van bestanden
  (`files.rs`). Eerst bouwen voor Mac en Windows, Linux volgt zodra de invoer daar werkt.

## 4c. Een ingebouwde SSH-terminal (gevraagd 2026-10-05)

- Een terminal in de app naar de apparaten die dat kunnen (Mac met Remote Login aan, Linux met sshd, Windows met OpenSSH, de
  Android-telefoon alleen met een SSH-app zoals Termux), zonder dat je een ander programma opent. Ontwerp: de app (Mac
  SwiftUI en de Tauri-app) toont een terminalvenster, de kern doet de SSH-verbinding (crate `russh`, sleutels in de
  sleutelhanger van het systeem, host key pinnen op eerste gebruik zoals de rest van Tandem pint), bij voorkeur door de
  bestaande versleutelde verbinding naar het apparaat te gebruiken als tunnel naar poort 22 zodat het ook buiten het LAN en
  zonder poorten openzetten werkt. Weergave met een bestaande terminalemulator (SwiftTerm op de Mac, xterm.js in de Tauri-app).
- **Grijs als het niet goed staat:** de knop op de apparaatpagina is grijs, met de reden ernaast, zolang het apparaat geen SSH
  aanbiedt (Mac: Remote Login uit; Linux: geen sshd; Windows: geen OpenSSH-server; telefoon: geen SSH-server) of er nog geen
  sleutel is ingesteld. Elk apparaat meldt in zijn `Hello.caps` of en hoe het SSH kan ontvangen (`ssh.host`) en de ander toont
  per geval de stappen om het aan te zetten. Zie ook de regel in de werkafspraken: instellingen zonder rechten worden grijs, niet
  verborgen.

## 4b. Quick Share en AirDrop

- Besloten 2026-10-05: Quick Share-protocol zelf in Tandem, zonder Google Play Services, op Android, Mac, Windows en Linux, alleen
  "Iedereen"-modus, met een schakelaar (standaard uit). Plan en onzekerheden in docs/QUICKSHARE.md. Nog niets gebouwd.
- AirDrop naar iPhones: niet te bouwen in een app van derden (AWDL), ook niet op Android zonder Google. Google doet het alleen in zijn
  eigen Quick Share. Wat overblijft voor iPhones: LocalSend-protocol ondersteunen (iPhone-vriend installeert LocalSend). Een QR-pagina
  is door de gebruiker afgewezen.
- Op de Mac kan een knop "Via AirDrop versturen" het systeemvenster openen (NSSharingService), dat is makkelijk en betrouwbaar.

## 4d. AirPlay (gevraagd 2026-12-06)

Gebouwd: Android, Linux en Windows als AirPlay-luidspreker voor geluid (de eerste AirPlay), zie `docs/AIRPLAY.md`. Op de Mac niet:
macOS heeft zijn eigen ontvanger. Wat open staat, op volgorde:

- **Een iPhone of iPad als zender** is nog niet gezien. Een Mac (macOS 27) verbindt en speelt af sinds de ontvanger de sleutel van
  het oude AirPort Express heeft (0.3.58, zie `docs/AIRPLAY.md`, "De sleutel"). Zonder die sleutel toonde de Mac de luidspreker wel
  maar wilde hij niet verbinden.
- **De hoes van het nummer** in de melding en in Instellingen (de zender stuurt hem al, de kern gooit hem nu weg).
- **Pauze, volgende en volume vanaf de ontvanger** (DACP, de afstandsbediening van AirPlay).
- **Een wachtwoord** op de luidspreker (AirPlay kent er een), voor een netwerk dat je deelt.
- **Gelijk lopen op de milliseconde** met andere luidsprekers: de ontvanger volgt nu de tijd van de zender op een paar milliseconden,
  maar trekt het verschil in kloksnelheid niet bij. Na een uur kan dat een tik geven.
- **AirPlay 2** (meerdere kamers, gebufferd geluid): vraagt de HomeKit-koppeling, een klok op UDP-poort 319 en 320 en vaste antwoorden
  uit FairPlay. Op Android kan het niet zonder root (poorten onder 1024). Alleen zinvol voor Linux en Windows, en dan nog groot.
- **Scherm spiegelen**: kan alleen met een nagebouwde FairPlay (de open code `playfair`, GPL-3.0, teruggerekend uit Apples
  beveiliging; het bekendste project dat hem gebruikt noemt de juridische status zelf onduidelijk). Niet bouwen zonder dat Mark daar
  bewust voor kiest. Technisch: H.264 naar `MediaCodec` op Android en naar de bestaande decoders op Linux en Windows; voor het
  geluid van een spiegeling (AAC-ELD) is er op Linux en Windows geen decoder.

## 5. Uiterlijk

- Icoontjes in de rondjes: de verhouding op Android en Mac nalopen (icoon onder de helft van de cirkel).
- Meer Material 3 Expressive: golvende voortgang bij overdrachten, de laadindicator, expressieve vormen.
- Klembordgeschiedenis-scherm op Android.
- Mac, rij Quick Share in het menubalkpaneel (gevraagd 2026-10-06): de knop Verstuur bestanden is lelijk door het paars, hij moet
  de vorm en kleur van de andere knoppen in het paneel krijgen. Het Quick Share-icoon in die rij heeft niet dezelfde
  hover-animatie als de andere iconen (de cirkel die zich vult en het symbool dat wit wordt, zoals bij Invoegen vanaf telefoon
  en Klembordgeschiedenis): zelfde `RoundIconButton` gebruiken. Zie `UI/QuickShareMenu.swift` en `UI/MenuBarPanel.swift`.

## 5b. Android: delen en de Mac bedienen (gevraagd 2026-10-06)

Gedaan in 0.1.64, nog niet op een toestel gezien: deelstatus groen of rood met stop-icoon op de apparaatpagina (`LiveDeviceSection`),
stoppen van de telefoon als het Mac-venster sluit (ook de warme opname), de vraag Altijd toestaan weg, het beeld dat met het
toetsenbord mee omhoog gaat en de ronde knoppen Aanraken en Toetsenbord (`ScreenViewerScreen`), scrollen met twee vingers als
gebundelde veegbewegingen (`RemoteInput.playScroll`), de hover-uitleg onderin het Mac-telefoonvenster weg, de uitleg over de
extra toestemming die zelf opent, de Quick Share-rij op de Mac, Wat is er nieuw bij Updates. Nog open uit deze sectie: de
deelstatus ook in de tegels en de melding, Control this Mac nog soepeler (meten op een toestel), geluid zonder de vraag naar
scherm delen (kan niet, wel uitleggen), bellen via de Mac.

- **Geluid delen zonder scherm delen:** het systeem kan geluid van andere apps alleen opvangen met `MediaProjection`
  (`AudioPlaybackCapture`), en daar hoort altijd de vraag van Android bij ("begin met opnemen of casten", met de keuze voor een
  app of het hele scherm). Dat kan Tandem niet omzeilen. Wat wel kan: bij alleen geluid wordt er geen beeld gecodeerd of
  verstuurd (`SoundShareService` doet dat al apart van `LiveShareService`) en de vraag wordt zo uitgelegd dat het duidelijk is
  dat alleen geluid gaat; de keuze "een app" boven "hele scherm" voorstellen. Nog te controleren op het toestel of de tekst van
  het systeem toch over scherm delen gaat en of we een eigen uitleg voor de vraag kunnen tonen.
- **Deelstatus zichtbaar en stoppen met een tik:** wat de telefoon deelt (scherm, camera, geluid, Control this Mac) krijgt een
  kleur: groen als het gewoon bezig is, rood als het scherm of de camera live te zien is. Het icoontje in de tegel, de
  melding en de pagina verandert dan in een stop-icoon, zodat een tik het beeindigt. Eén plek voor die staat (`LiveShare`
  heeft de toestand al), de tegels in Snelle instellingen en de rijen op de apparaatpagina lezen die.
- **Control this Mac soepeler:** het beeld (`ScreenViewerScreen.kt`, `VideoSurface`) en de bediening (aanraken, slepen,
  scrollen, toetsenbord) lopen nu per gebaar door elk een eigen pad; de aanraking moet zonder merkbare vertraging worden
  doorgegeven (geen herhaalde allocaties, gebaren gebundeld per frame, de pointer-datagrammen direct) en het scherm moet
  zonder haperen meebewegen.
- **Knoppen Toetsenbord en Muis:** de ronde hoeken horen dynamisch mee te veranderen met aan of uit, zoals bij de knoppen van
  de trackpad (de ene wordt een cirkel/pil naast de andere, de aangezette knop vult zich). Zelfde component als de trackpad-rij
  hergebruiken.
- **Toetsenbord open in staande stand:** het beeld van de Mac blijft nu in het midden van het scherm staan terwijl het
  toetsenbord de onderste helft bedekt. Het beeld moet met het toetsenbord omhoog schuiven (en kleiner worden als dat past),
  zodat het deel waar je op typt in beeld blijft (`WindowInsets.ime`, het beeld in een kolom die de inzet volgt met een
  veer).

- **Uitleg over de extra toestemming (gevraagd 2026-10-06):** het is onduidelijk dat je voor het bedienen van de telefoon vanaf de
  Mac, terwijl het scherm wordt gespiegeld, nog een toestemming moet geven (Toegankelijkheid voor Tandem op de telefoon, en het
  scherm delen zelf). Toon dat als stappen met een vinkje per stap, op de Mac in het telefoonvenster (de kaart Deze telefoon
  bedienen) en op de telefoon in de melding van het delen, zodat de volgorde en het waarom duidelijk zijn. Elke stap grijs tot hij
  gedaan is.
- **De vraag "keuze onthouden" weg (gevraagd 2026-10-06):** Tandem vraagt zelf of een keuze onthouden moet worden bij het delen
  van het scherm, terwijl Android toch elke keer zijn eigen bevestiging vraagt. Onze eigen vraag is dan overbodig: weg, en het
  beleid (vragen, altijd, nooit) blijft een instelling.
- **Hover bij de knoppen onderin het telefoonvenster op de Mac (gevraagd 2026-10-06):** de uitleg die opkomt bij de knoppen onderin
  (`Live/LiveView.swift`) is lelijk en moet weg; een gewone systeem-tooltip met de naam is genoeg, geen eigen animatie.
- **Scrollen met twee vingers op een telefoon die zijn scherm deelt (gevraagd 2026-10-06):** het scrollen vanaf de Mac komt niet aan.
  Zonder root of Shizuku kan een app op Android alleen gebaren afspelen met de toegankelijkheidsservice (`dispatchGesture`), geen
  echte muis of toetsenbord (`InputManager.injectInputEvent` is voor het systeem). Plan: de scrollgebeurtenis van de Mac
  (trackpad met twee vingers, ook de uitloop) wordt een korte veeg op de telefoon, in stukken van ongeveer 16 ms zodat hij
  vloeiend loopt, met de richting omgekeerd of niet volgens de instelling "natuurlijk scrollen". Een echt toetsenbord en echte muis
  is alleen mogelijk met Shizuku (de optionele modus uit het klembordontwerp) of door de telefoon via Bluetooth als HID te laten
  koppelen aan de Mac (dat is de andere kant op: de Mac zou dan als muis voor de telefoon moeten dienen, en macOS kan dat niet
  als app).

- **Venster op de Mac sluiten stopt het delen op de telefoon (gevraagd 2026-10-06):** als het Android-scherm op de Mac wordt
  weggeklikt moet de telefoon ook stoppen met delen (de opname, de melding en de tegel). Nu stopt alleen het venster. De Mac stuurt
  bij het sluiten `media_stop` en Android moet daarop `ScreenPipeline` en `LiveShareService` echt beeindigen (ook bij een
  verbinding die wegvalt); het pictogram in de statusbalk verdwijnt dan.
- **Bellen via de Mac (gevraagd 2026-10-06, de vraag was: kan dat?):** een gesprek op de telefoon met de microfoon en de luidsprekers van
  de Mac, zoals de Continuity-integratie tussen iPhone en Mac, en een melding op de Mac als je bezig bent met bellen om het gesprek
  naar deze Mac te verplaatsen. Eerlijk antwoord: het geluid van een gewoon gesprek is voor een app op Android niet te pakken. Het
  opnemen van gespreksgeluid (`VOICE_CALL`) en het afspelen van geluid in het gesprek is voor niet-systeemapps geblokkeerd, en
  `AudioPlaybackCapture` slaat telefonie over. Een Mac kan wel handsfree van een Android-telefoon zijn, maar weigert het spraakkanaal
  (getest op 2026-11-04, de uitkomst staat in `docs/PARITY.md`). Windows kan dat wel (Phone Link doet het via HFP), dus voor de pc is er een weg. Wat
  Tandem op de Mac wel kan, zonder dat geluid: de melding met naam en nummer, opnemen, ophangen, dempen en luidspreker aanzetten
  (`TelecomManager`, `ANSWER_PHONE_CALLS`) vanaf de Mac, en een venster als er gebeld wordt met die knoppen. Het verplaatsen van het
  geluid zelf werkt dan alleen met een andere weg: bellen via een VoIP-app (Wi-Fi bellen via Tandem, SIP) of de telefoon als
  Bluetooth-HID/HFP-apparaat, en die wegen zijn per stuk nog niet onderzocht.

  De knoppen "Naar hier verplaatsen" en "Call terugzetten" (0.2.76 tot 0.2.83) verplaatsten nooit geluid: ze zetten alleen een vlag. In 0.2.84
  zijn ze weg, het belkaartje is weer compact, en dempen werkt nu echt, op de telefoon zelf, vanaf elke computer.

  Opnieuw gevraagd op 2026-11-04, ook via Magisk of Shizuku: die route blijft ongebouwd om de reden bij "Bellen met het geluid op de computer".
  Wat nog kan: Linux als Bluetooth-headset van de telefoon (nog uit te zoeken, de laptop moet daarvoor aan staan), en voor de Mac een tweede
  Bluetooth-radio die macOS niet beheert: een USB-dongle aan een Linux-VM of een Raspberry Pi die het geluid over het netwerk naar de Mac stuurt
  (opzet staat in PhoneBridge, daar nog niet bevestigd). Niet rechtstreeks op de Mac: BTstack meldt daarbij kernel panics op macOS 26.0 tot 26.4.

- **Wat is er nieuw bij Updates en back-up (gevraagd 2026-10-06):** op Android staat Wat is er nieuw (`ChangelogScreen`) nu onder Over;
  het hoort in de categorie Updates en back-up van Instellingen (`settings_cat_updates`), bij de updatecontrole. Over houdt alleen
  versie en licenties. Op de Mac staat het blok Wat is er nieuw (`SettingsView.swift`) bij Over: dezelfde verhuizing naar de
  sectie Updates. Het sleutelwoordenlijstje in `strings_settings.xml` meeverhuizen.
- **Alleen tonen wat aanstaat in het menu Diensten (gevraagd 2026-10-06):** Verstuur met Quick Share, Verstuur met Tandem en
  Voeg in vanaf telefoon horen niet in Diensten te staan als die functie uit staat (Quick Share uit, klembord uit, geen
  telefoon die het kan). De regels staan vast in `Info.plist` (`NSServices`); een regel kan alleen verborgen worden door hem uit
  het plist te halen of door de dienst bij het kiezen te weigeren. Plan: Info.plist krijgt alleen de regels van functies die
  aanstaan, geschreven bij het starten en bij het wisselen van de schakelaar (en `NSUpdateDynamicServices()` aanroepen), of
  `validRequestor` laten antwoorden met nil zodat macOS de regel grijst of verbergt. Uitzoeken welke van de twee werkt zonder
  herstart van de app. Bevinding 2026-10-07: macOS leest de Diensten uit de `Info.plist` van de app en die staat in de
  ondertekende bundel, dus een regel verbergen op het moment dat een schakelaar uitgaat kan niet zonder de app opnieuw te
  ondertekenen of de voorkeuren van de gebruiker voor het menu (`pbs`) te veranderen, en dat laatste is aan de gebruiker. Nu
  zegt een regel die uit staat dat de functie uit staat (een melding), en dat blijft zo. Keuze voor Mark: de regels Quick Share en
  Invoegen vanaf telefoon uit het plist halen (dan staan ze er nooit) of laten staan met de melding.

## 8. Alles op alle systemen (gevraagd 2026-10-06)

Alle functies die voor de Mac zijn gebouwd moeten ook werken op Windows en Linux, en tussen alle systemen onderling: van Linux naar
Windows, van Windows naar de Mac, en andersom, niet alleen telefoon naar computer. Aanpak: docs/PARITY.md heeft de tabel (geschreven 2026-10-07, bijhouden na elke versie), met per
functie (bestanden, klembord, meldingen, muziek en geluid, bestanden bekijken, Quick Share, gedeelde muis en toetsenbord,
slepen van bestanden over de rand, scherm delen en bedienen, telefoonscherm en camera, Invoegen vanaf telefoon, ssh-terminal,
bellen) en per paar systemen of het werkt, grijs is of ontbreekt, en dan afwerken van boven naar onder. Vragen aan Mark als
iets niet duidelijk is: welke volgorde (eerst Windows of eerst Linux), en welke functies van de Mac horen er niet bij omdat ze
aan macOS zelf vastzitten (Diensten-menu, Controlecentrum, AirDrop-knop).

## 7. Kwaliteit en documentatie

- Remote desktop: adaptieve kwaliteit volledig (nu alleen via bitrate-meldingen), HEVC, meerdere
  kijkers, statistieken testen.
- docs/SCREEN.md bijwerken (cursor in het beeld, capnamen `screen.host`, `screen.view`, `camera.host`,
  `camera.view`) en docs/PROTOCOL.md (`Status.muted`, `MediaOffer`).
- `what_the_policy_says_no_to_is_refused` (tests/files.rs) viel eenmaal om in CI op Ubuntu met "connection lost" en slaagde bij herhalen:
  uitzoeken of de verbinding te vroeg sluit nadat het beleid iets weigert, of dat de test te snel leest.
- Mesh-tests die onder CPU-load soms falen (`sound_travels_as_datagrams_and_arrives_in_order`,
  `status_reaches_the_other_device`): eerst rustig opnieuw draaien, dan eventueel stabieler maken.

## Werkafspraken voor deze fase

- Hooguit twee agents tegelijk, laat ze vaak committen, en vraag ze Mac-testkopieen met `open -n -g -j`
  te starten en af te sluiten (anders vullen ze het Dock van de gebruiker).
- Na elke afgeronde wijziging: changelog, tests, CI groen, tag, release controleren.

## Shizuku/Magisk oplossing voor gespreksgeluid op Mac (2026-11-04)

Geparkeerd door Mark op 2026-11-04. Niet gebouwd, om de reden bij "Bellen met het geluid op de computer". `CallAudioService` (0.2.87 tot 0.2.90) las geen gespreksgeluid maar de gewone
microfoon, stopte nooit en is in 0.2.91 weg, samen met de knoppen. 0.2.92 en 0.2.93 brachten ze terug, met Shizuku-functies die alleen "gelukt" meldden; beide releases zijn niet afgekomen en in 0.2.94 is het weer weg.
Wat hieronder staat is de analyse van toen, geen plan.

Claude AI analyseerde waarom het spraakkanaal (SCO) niet werkt en of een Shizuku-oplossing haalbaar is.

### Het probleem
- **Mac weigert SCO**: `bluetoothd` rejecteert met `HOST_REJ_RESOURCES`, `connectSCO` en `transferAudioToComputer` geven `kIOReturnUnsupported` (0xE00002C7)
- **Android blokkeert**: apps krijgen geen toegang tot gespreksgeluid (`VOICE_CALL` alleen voor systeemapps)
- `IOBluetoothAddSCOAudioDevice` doet sinds macOS 10.9 niets meer; PhoneBridge vond dezelfde weigering op macOS 27

### De Shizuku-oplossing (werkingsprincipe)
1. **Rechten**: hulpproces met systeemrechten via Magisk of Shizuku (Shizuku werkt ook op normale Android, alleen even updaten)
2. **Stem van de ander**: proces leest gespreksgeluid uit en Tandem stuurt versleuteld naar Mac
3. **Op de Mac**: Tandem speelt die stem af + neemt eigen stem op met Mac-microfoon
4. **Jouw stem terug**: gaat naar telefoon, hulpproces zet het de gesprekslijn op; telefoon microfoon moet uit

### Risico's en onzekerheden
- **Stap 4 (stem terug)**: onzekerst - hangt af van Sony audiosoftware; werkt mogelijk niet op alle telefoons
- **Vertraging**: geluid gaat twee keer over netwerk = grotere vertraging, praten door elkaar
- **Echo**: Mac-speakers = echo terug, behalve met echo-onderdrukking
- **Alleen voor Shizuku/Magisk**: werkt niet op gewone Android telefoon (geen systeemrechten)
- **Elke Android-update kan het breken** (workaround op systeem-API's)

### Zekerheid schatting: 70-80% dat het in de praktijk werkt
- Afhankelijk van telefoonfabrikant (Sony is onzekerst)
- Niet een "eenduidige oplossing" maar workaround die redelijk betrouwbaar zou moeten zijn
- UI is verbeterd, alleen onderliggende techniek bouwen

### Wat te bouwen (techniek, geen UI)
- Shizuku hulpproces: gespreksgeluid uitlezen + terugzetzen naar gesprekslijn
- Mac kant: audio stream ontvangen + afspelen + microfoon opnemen + terugsturen
- Echo-onderdrukking op Mac
- Netwerk buffering voor vertraging
