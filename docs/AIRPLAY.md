# AirPlay in Tandem

Doel: een iPhone, iPad of Mac kiest een telefoon, Linux-pc of Windows-pc met Tandem in zijn AirPlay-menu en speelt er zijn geluid
op af. Aan en uit te zetten met een schakelaar, standaard uit, met een eigen naam.

Wat er is: de eerste AirPlay, die voor geluid (RAOP). Wat er niet is: AirPlay 2 en scherm spiegelen (zie "Wat niet gebouwd is").
Op de Mac bouwt Tandem geen ontvanger: macOS heeft er sinds versie 12 zelf een (Systeeminstellingen › Algemeen › AirDrop en
Handoff), en Tandem vraagt macOS 26, dus elke Mac met Tandem heeft hem. In Instellingen › Geluid en muziek staat een rij die die
plek opent.

## Hoe het werkt

Alles van het protocol zit een keer in de kern (`crates/tandem-core/src/airplay/`). De apps krijgen gewone samples (16 bit, 44100
Hz, stereo) in de goede volgorde en op het goede moment, en spelen ze af. Geschreven aan de hand van de openbare beschrijvingen van
het protocol (de "Unofficial AirPlay Protocol Specification" en wat shairport-sync over zijn werking documenteert). Er is geen code
van andere projecten overgenomen (wel een sleutel, zie "De sleutel") en er zijn geen afhankelijkheden bijgekomen.

- **Vinden** (`service.rs`): mDNS, servicetype `_raop._tcp`, naam `<12 hex>@<naam>`. De 12 tekens staan waar bij een echt
  basisstation het hardware-adres staat en komen uit het Tandem-id van het apparaat, zodat een zender het apparaat na een herstart
  herkent. In de TXT-regels staat wat de ontvanger kan: `cn=0,1` (PCM en ALAC), `et=0,1` (niet versleuteld, of versleuteld op de
  manier van het oude AirPort Express, zie "De sleutel"), `md=0,1,2` (titel, hoes, voortgang), `tp=UDP`.
- **Afspreken** (`rtsp.rs`, `sdp.rs`): de zender praat RTSP over TCP: OPTIONS (met een `Apple-Challenge`, zie "De sleutel"),
  ANNOUNCE (wat hij stuurt, als SDP, met zijn naam in de regel `i=`), SETUP (de UDP-poorten), RECORD, SET_PARAMETER (volume, titel en
  artiest), FLUSH (pauze of spoelen), TEARDOWN. Tijdens het afspelen stuurt een Mac om de paar seconden een OPTIONS als teken van leven.
- **Geluid** (`rtp.rs`, `alac.rs`): ALAC in RTP over UDP, 352 samples per pakket. De decoder is van Tandem zelf, geschreven naar de
  beschrijving van het formaat in Apples open ALAC (Apache 2.0) en getest tegen geluid dat de encoder van macOS heeft ingepakt
  (`tests/data/airplay/`, te maken met `make-vectors.py`).
- **Op tijd** (`playout.rs`): pakketten komen ongeveer twee seconden voor ze te horen moeten zijn. De zender zegt elke seconde
  welke sample nu te horen hoort te zijn; de buffer houdt elk pakket vast tot zijn moment en geeft het dan aan de app, iets eerder
  zoveel als de eigen speler van de app nodig heeft. Zo loopt beeld op de zender gelijk met het geluid hier.
- **Kwijt** (`playout.rs`): een pakket dat ontbreekt wordt tot drie keer opnieuw gevraagd over het besturingskanaal. Komt het niet,
  dan is het acht milliseconden stil op die plek.
- **Volume**: de kern past het volume van de zender toe op de samples, de apps hoeven daar niets voor te doen.

Een zender tegelijk. Een tweede krijgt "bezet" tot de eerste stopt.

## Veiligheid

Zolang de schakelaar aan staat kan iedereen op hetzelfde netwerk het apparaat zien en er geluid op afspelen, zoals bij een gewone
AirPlay-luidspreker. Daarom staat hij standaard uit. Verder:

- Alleen verbindingen vanaf het lokale netwerk (privé-adressen), hooguit acht tegelijk en drie per adres. Een verbinding zonder
  sessie gaat dicht na dertig seconden stilte, en in elk geval na een minuut.
- Elke grootte uit het netwerk is begrensd voor er iets voor wordt vastgehouden: de kop van een verzoek 8 KiB, de inhoud 1 MiB, een
  UDP-pakket 2 KiB, de buffer 1024 pakketten. Lengtes in ALAC, SDP en DMAP worden nooit vertrouwd.
- UDP telt alleen vanaf het adres van de zender waarmee de sessie is afgesproken.
- De tests sturen willekeurige en afgekapte bytes naar elke lezer en naar de poorten van een lopende sessie.

Het geluid van een Apple-apparaat komt versleuteld, maar dat beschermt niets: de sleutel is al sinds 2011 openbaar (zie hieronder).
Iedereen op het netwerk die meeluistert kan het dus lezen, zoals bij elke luidspreker van de eerste AirPlay.

## De sleutel

Een zender van Apple wil alleen verbinden met een luidspreker die kan bewijzen wat hij is. Zonder dat toont een Mac hem wel in zijn
lijst, maar geeft bij het kiezen "Could not connect" (in zijn logboek: "No supported authentication types"; gezien op macOS 27,
2026-12-06). De enige vorm die geen chip met licentie vraagt is die van het eerste AirPort Express: de zender stuurt in OPTIONS een
`Apple-Challenge`, de ontvanger ondertekent die met de privésleutel van dat basisstation (`Apple-Response`), en de zender pakt de
AES-sleutel van het geluid in met dezelfde sleutel (RSA-OAEP). Elk geluidspakket is daarna AES-128-CBC.

Die privésleutel is in 2011 uit de firmware van het basisstation gehaald en sindsdien openbaar; elke open luidspreker van dit soort
heeft hem. Hij staat in `rsa.rs` (overgenomen uit de openbare broncode van shairport-sync, als twee getallen), samen met het beetje
RSA dat ervoor nodig is. Dat is eigen code en mag eenvoudig zijn, juist omdat er niets geheim te houden valt. Mark koos hier op
2026-12-06 voor, nadat bleek dat zijn Mac zonder niet wil verbinden. Het is geen sleutel die Apple heeft vrijgegeven.

Gezien op 2026-12-06 met de testontvanger `airplay_receive` en een Mac met macOS 27 als zender: de Mac neemt het antwoord aan en een
halve minuut muziek komt zuiver binnen.

## Per apparaat

- **Android** (`airplay/AirPlayHost.kt`, `AirPlayPlayer.kt`): een `AudioTrack`, geluidsfocus, de melding met Stop. Zolang de
  schakelaar aan staat houdt de telefoon multicast open om gevonden te worden; dat kost wat accu.
- **Linux en Windows** (`windows/src-tauri/src/airplay.rs`): dezelfde speler als voor het geluid van een ander apparaat
  (`sound.rs`, cpal).
- **Mac**: de rij in Geluid en muziek, zie boven.

## Wat niet gebouwd is

- **AirPlay 2** (meerdere kamers, gebufferd geluid): vraagt een klok op UDP-poort 319 en 320. Een Android-app mag die zonder root
  niet openen, en op Linux vraagt het extra rechten. Het vraagt ook de koppeling van HomeKit en vaste antwoorden uit FairPlay.
- **Scherm spiegelen**: kan alleen met een nagebouwde FairPlay. Die bestaat als open code, maar is teruggerekend uit Apples
  beveiliging en de makers noemen de juridische status zelf onduidelijk. Tandem staat openbaar op naam, dus dit wordt niet gebouwd
  zonder een bewuste keuze. Op Linux en Windows ontbreekt bovendien een decoder voor het geluid van een spiegeling (AAC-ELD).
- De hoes van het nummer, een wachtwoord op de luidspreker en pauze of volgende vanaf de ontvanger.

## Testen zonder Apple-apparaat

- `cargo test -p tandem-core --test airplay` speelt hele sessies na over loopback, met een kleine zender voor de tests
  (`tests/airplay_support/`).
- `cargo run -p tandem-core --example airplay_receive -- "Naam" [bestand.wav]` zet een ontvanger op het netwerk, schrijft wat
  binnenkomt naar een WAV-bestand en laat zien welke verzoeken de zender doet. Zo is op een Mac te proberen wat een Mac als zender doet.
- `cargo run -p tandem-core --example airplay_send -- <adres:poort> [seconden]` speelt een toon naar een ontvanger.
