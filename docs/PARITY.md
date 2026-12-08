# Wat werkt waar

De tabel van sectie 8 van docs/ROADMAP.md: per functie en per systeem of het er is. De doelstelling van Mark (2026-10-06): alles wat
er voor de Mac is moet ook op Windows en Linux werken, en tussen alle systemen onderling (Linux naar Windows, Windows naar de Mac, en
andersom), niet alleen telefoon naar computer. Een kruisje betekent dat het er nog niet is, een streepje dat het niet past bij dat systeem.

Betekenis: `ja` gebouwd (en nergens op een echt toestel gezien tenzij er `bekeken` staat), `deels` er is een stuk van, `nee` ontbreekt.
Deze tabel is voor het laatst nagelopen tegen de code van 0.1.84 (2026-10-16) en moet na elke versie bijgewerkt worden. Van Windows en Linux is bijna niets op een echt toestel gezien.

| Functie | Android | Mac | Windows | Linux |
| --- | --- | --- | --- | --- |
| Koppelen met QR, link en code van 8 cijfers, uitnodigen | ja, bekeken (emulator) | ja | ja | ja |
| Bestanden, klembord, links, tekst sturen en ontvangen | ja | ja | ja | ja |
| Een apparaat op non-actief zetten voor de hele kring: er gaat niets heen of vandaan, laten afgaan en weer aanzetten werken nog | ja | ja | ja | ja |
| Snelmenu op een apparaat (bestanden, klembord, laten afgaan, muis, scherm, actief, instellingen, verwijderen) | ja (lang drukken op de kaart; zonder universele muis, die heeft de telefoon niet) | ja (rechtsklik in de zijbalk) | ja (rechtsklik in de zijbalk en het paneel) | ja (rechtsklik in de zijbalk en het paneel) |
| Meldingen van de telefoon tonen op de computer | bron | ja | ja | ja |
| Antwoorden op meldingen, bellen en gemiste oproepen tonen | bron | ja (zwevend belvenster) | ja (de knoppen van de telefoon en antwoorden in de lijst Meldingen; de toon zelf heeft geen knoppen: de toon van Windows geeft een druk op een knop alleen terug aan een app met een eigen COM-dienst; zwevend belvenster met Opnemen, Weigeren en Ophangen; nooit gezien) | ja (meldingen met de knoppen van de telefoon; antwoorden in de lijst Meldingen, want de meldingen van GNOME hebben geen veld om te typen; nooit gezien; zwevend belvenster als op Windows, onder Wayland kiest het bureaublad de plek en houdt het niet bovenop) |
| De microfoon van de telefoon dempen tijdens een gesprek, vanaf het belvenster | bron (zegt zelf of hij gedempt is, ook als dat op de telefoon gebeurt) | ja | ja (nooit gezien) | ja (nooit gezien) |
| Het geluid van een gesprek op de computer (praten via de microfoon en luidsprekers) | bron | nee, zie hieronder | nee, wel los van Tandem met Telefoonkoppeling | nee, volgens eerdere notities wel los van Tandem via Bluetooth (niet nagekeken) |
| Muziek van de telefoon bedienen vanaf de computer | bron | ja | ja (mediatoetsen van het systeem) | ja (MPRIS, getest op een sessiebus in CI) |
| Muziek en volume van de computer bedienen vanaf de telefoon en het horloge | bediening | ja | ja, zonder hoes | ja, zonder hoes |
| Een seintje naar de telefoon of het horloge vanaf de computer (`Tandem notify "tekst"`) | ontvangt | ja | ja | ja |
| Vanaf een computer het horloge als muis of als tafelmuis openen en weer sluiten; de tegel zegt of het horloge deze computer bestuurt, of een andere | - (de telefoon geeft het door) | ja, gebouwd, niet op het toestel bekeken | ja, bekeken met `mock.js` | ja, bekeken met `mock.js` |
| Het horloge van de telefoon zien (verbonden, batterij), laten rinkelen, hernoemen en ontkoppelen | ja, op een eigen pagina (koppelen ook) | ja, een eigen pagina vanuit de zijbalk, en in het menu | ja, een eigen pagina vanuit de zijbalk, en in het paneel | ja, een eigen pagina vanuit de zijbalk, en in het paneel |
| Op de pagina van het horloge: of het je slaap opneemt, een kaart Gezondheid met de laatste nacht, stappen en rusthartslag, en de keuzes muis, stil tijdens je slaap, zacht wekken en hartslag de hele dag; onderaan Instellingen van dit apparaat (naam, horloge-app, ontkoppelen). Het stappendoel staat bij Gezondheid, in een venster met min en plus. Een computer verandert ze op de telefoon, die ze doorgeeft; een telefoon ouder dan 0.3.1 noemt ze niet en dan vraagt de computer om bij te werken | ja, op de pagina van het horloge met de stappen van vandaag, en de keuzes ook bij Gezondheid; gebouwd, nog niet op het toestel bekeken | ja, gebouwd en met verzonnen gegevens bekeken | ja, gebouwd en met `mock.js` bekeken | ja, gebouwd en met `mock.js` bekeken |
| Klembordgeschiedenis | ja | ja | ja | ja |
| Een wachtwoord uit een wachtwoordmanager blijft op het eigen apparaat (niet versturen, niet in de geschiedenis) | met Shizuku (`EXTRA_IS_SENSITIVE`); zonder Shizuku gaat het klembord alleen als je het zelf deelt | ja (`ConcealedType`, `TransientType`) | ja (`ExcludeClipboardContentFromMonitorProcessing`, nooit gezien) | ja via de X-laag (`x-kde-passwordManagerHint`, ook onder Wayland zolang XWayland draait; nooit gezien) |
| Een screenshot staat meteen op het klembord van de andere apparaten (schakelaar in de klembordinstellingen, alleen naar apparaten met klembord aan; bij de ontvanger alleen als klembord, nooit als bestand dat blijft) | ja (MediaStore, map Screenshots) | ja (map uit `com.apple.screencapture`, met Control via het klembord) | ja (map Screenshots, Knipprogramma via het klembord, eenmaal) | ja (map Screenshots in Afbeeldingen, ook vertaald; GNOME via het klembord, eenmaal; nooit gezien) |
| Quick Share (ontvangen en versturen, tekst en links) | ja | ja | ja | ja |
| AirPlay-luidspreker: een iPhone, iPad of Mac speelt zijn geluid op dit apparaat (alleen geluid, de eerste AirPlay; schakelaar met een naam, standaard uit) | ja, bekeken met de testzender (emulator); de kern is gehoord vanaf een Mac (testontvanger op de Mac), de telefoon zelf nog niet | - (macOS heeft zelf een AirPlay-ontvanger, zie onder; een rij in Geluid en muziek opent hem) | ja (nooit gehoord) | ja (nooit gehoord) |
| Bestanden van een telefoon bekijken en kopieren | bron | ja | ja | ja |
| De bestanden van een telefoon als vaste plek in de zijbalk van de bestandsbeheerder | bron | ja met de Developer ID-build: File Provider, een plek onder Locaties (nooit geïnstalleerd gezien); anders een gekoppelde WebDAV-schijf | nee: vraagt de Cloud Files API (sync root met plaatshouders), nog niet gebouwd; de knop is grijs en zegt het. Wel de bestanden bekijken en kopiëren in de app | ja: GVfs-mount van de WebDAV-server en een bladwijzer in GTK (Bestanden, Nemo, Thunar, Caja), alleen met `gio`; nooit gezien. Niet in Dolphin |
| Eigen mappen aanbieden aan andere apparaten (host) | ja | ja | ja (instellingen, nooit gezien) | ja (instellingen, nooit gezien) |
| Telefoonscherm en camera tonen | bron, en kijker van het scherm van een andere telefoon (bekeken tussen twee emulators); de camera van een andere telefoon nog niet | ja, bekeken (emulator) | ja | ja (eigen decoder, nooit gezien) |
| De camera van de telefoon als webcam van de computer | bron (voorcamera) | nee, vraagt een camera-extensie met een betaalde Apple Developer-account (later) | nee, nog niet gebouwd (`MFCreateVirtualCamera`, Windows 11); de knop is grijs en zegt het | ja: een PipeWire-bron met de rol camera, voor browsers (cameraportaal), OBS en andere PipeWire-apps; niet voor apps die alleen `/dev/video` lezen. Getest in een container met PipeWire 1.4, nooit met een echte telefoon of browser |
| De telefoon bedienen met het getoonde scherm | bron, en een andere telefoon bedienen: tikken, vegen, lang drukken, typen, Terug, Startscherm, Recente apps (bekeken tussen twee emulators) | ja | ja (knop, nooit gezien) | ja (knop, nooit gezien) |
| Invoegen vanaf telefoon (scan, foto) | bron | ja | ja (op het klembord, nooit gezien) | ja (op het klembord, nooit gezien) |
| Geluid van de telefoon op de computer | bron | ja | ja (nooit gehoord) | ja (nooit gehoord) |
| Telefoon als echte geluidsuitvoer van de computer (kiezen in het geluidsmenu) | bron | ja, Tandem Speaker met eigen driver (nooit geladen, vraagt eenmalig het wachtwoord) | - (geen virtueel apparaat zonder ondertekende driver, zie onder; de knop speelt het geluid via loopback zoals voorheen) | ja, Tandem Speaker als null-sink via pactl, gemaakt bij de eerste keer Gebruik als speaker of microfoon en weg bij afsluiten; daarna ook te kiezen in het geluidsmenu (nooit gehoord) |
| Telefoon als microfoon van de computer | bron (`audio.mic`) | ja, Tandem Microphone met dezelfde driver (nooit geladen) | - (zie onder, de knop is grijs en zegt waarom) | ja, Tandem Microphone als remap-source via pactl, gevoed met pacat (nooit gehoord) |
| Geluid en scherm van de telefoon zonder de vraag over schermopname | met Shizuku (app-op `PROJECT_MEDIA`) | - (geen Bluetooth-luidspreker, zie onder) | ook zonder Shizuku, als Bluetooth-luidspreker (nooit gehoord) | ook zonder Shizuku, als Bluetooth-luidspreker via BlueZ en PipeWire (nooit gehoord) |
| Scherm van de computer tonen aan andere apparaten en het laten bedienen (zoals TeamViewer) | kijkt en bedient | ja (host en kijker) | ja (host, GDI en OpenH264, kijker) | ja onder X11 (host, nooit gezien); onder Wayland geeft de portal met GStreamer beeld (op een echte laptop gezien als debugbeeld, delen met een kijker nog niet); kijker ja, het scherm van een Mac gezien in een venster op een echte laptop (0.1.75) |
| De computer bedienen vanaf de telefoon (trackpad, toetsenbord, aanraken) | bron | ja | ja | ja: X11, en onder Wayland via een portalsessie met het beeld (0.1.83, nooit gezien) |
| Een computer bedienen vanaf een andere computer (gedeelde muis) | nee | ja (hoofd en bestuurd) | ja (hoofd en bestuurd) | deels: bestuurd (X11 en Wayland met de RemoteDesktop-portal), hoofd alleen onder Wayland via de InputCapture-portal (nooit gezien), niet onder X11 |
| Bestanden slepen over de rand bij de gedeelde muis | nee | ja, beide kanten (dropzone aan de rand, bestanden landen in het Finder-venster of op het bureaublad) | ja als bestuurde pc (dropzone, landen op het bureaublad), niet als hoofd | idem als Windows, onder X11 |
| Een sleep van foto, bestand of tekst gaat mee over de rand (Mac als hoofd), op de plek van de aanwijzer | nee | ja, als hoofd (tekst plakt op de plek, bestanden landen na het loslaten) | ja als bestuurde pc (tekst: klik en plakken) | ja als bestuurde pc (tekst: middelste klik; bestanden in Downloads, met een kaartje onder de aanwijzer om ze verder te slepen, nooit op een echt bureaublad gezien) |
| De aanwijzer komt direct terug als de verbinding wegvalt of de klep dichtgaat (levensteken, standaard 2 seconden) | nee | ja | ja (hoofd en bestuurd) | ja (bestuurd), klep via instelling |
| Tailscale gaat vanzelf aan als een apparaat niet bereikbaar is en Tailscale het zou bereiken | ja (melding aan de Tailscale-app) | ja (`tailscale up`) | ja (`tailscale up`) | ja (`tailscale up`, vraagt eenmalig `--operator`) |
| Meerdere schermen naast de hoofdcomputer, te slepen en op schaal (zoals de weergave-instellingen van een desktop) | nee | ja, als hoofd (`ArrangementEditor`) | ja, als hoofd (`arrange.js`) | ja onder Wayland als hoofd (zelfde `arrange.js`, nooit gezien), niet onder X11 |
| De telefoon als scherm voor de gedeelde muis (aanwijzer als overlay, tikken via Toegankelijkheid) | ja (`PointerIn`, nooit op een echte telefoon gezien) | als hoofd ja | als hoofd ja (`arrange.js`, nooit gezien) | als hoofd ja onder Wayland (nooit gezien) |
| De kant van een apparaat vanzelf opnieuw zoeken met de stille sweeps zodra het ertoe doet: het apparaat is verplaatst, de gedeelde muis gaat ervoor aan (schakelaar, menu, indeling), de aanwijzer duwt tegen de rand tegenover de plek van het apparaat. Alleen met de gedeelde muis of een tweede scherm voor dat apparaat aan, en Zelf de kant nagaan aan | zegt dat hij verplaatst is (bewegingssensor, hooguit eens per minuut, alleen met Tandem in beeld, zie hieronder) | ja, als hoofd | ja, als hoofd | als hoofd, behalve de duw tegen de rand (zie hieronder) |
| Muis, toetsen en scherm onder Wayland via de portals van het bureaublad (eenmalige toestemming die wordt onthouden) | n.v.t. | n.v.t. | n.v.t. | invoer gezien (token bewaard); beeld, tweede scherm en bediening in een sessie sinds 0.1.82 en 0.1.83, nooit gezien |
| SSH-terminal naar een computer | ja (JSch en xterm.js, nooit tegen een echte computer geprobeerd) | ja | ja | ja |
| Hotspot van de telefoon vanaf de computer | bron | ja | nee (heeft geen Bluetooth-code) | nee (Bluetooth is er sinds 0.1.82, het verzoek niet) |
| Hotspot per telefoon onthouden, en een melding als een telefoon een nieuwe of veranderde hotspot heeft (naam of wachtwoord) | bron: zegt zijn eigen hotspotnaam (Shizuku) en geeft het wachtwoord op een ja van de computer | ja (`HotspotProfiles`, melding plus rij in het paneel, wachtwoord ophalen bij de telefoon) | nee, er is hier niets te onthouden of te melden zolang het hotspotverzoek zelf er niet is | idem als Windows |
| Zeggen dat een computer vergrendeld is als iemand zijn scherm vraagt | bron (nvt) | ja | ja (`OpenInputDesktop`; een UAC-vraag telt ook als vergrendeld) | ja (logind `LockedHint`) |
| Een ander apparaat vergrendelen | ja, beide kanten (ontvangen via de toegankelijkheidsdienst) | ja, beide kanten (ontvangen via `SACLockScreenImmediate`) | ja, beide kanten (`LockWorkStation`) | ja, beide kanten (`loginctl lock-session`) |
| Geluidsstand van een telefoon wisselen: geluid, trillen, niet storen | ja, beide kanten | ja, knop | ja, knop | ja, knop |
| Een vergrendelde computer bereiken en ontgrendelen | bron (nvt) | ja (via Scherm delen van macOS) | nog niet (kan alleen met een eigen Windows-dienst die als SYSTEM het inlogscherm vastlegt, zoals Chrome Remote Desktop; staat op de roadmap) | nee op GNOME (getest 2026-11-01 op Fedora 44, GNOME 50: GNOME Remote Desktop logt in maar Mutter weigert een nieuwe sessie zolang het scherm vergrendeld is, "Session creation inhibited"; Remote Login van GNOME maakt een nieuwe sessie via RDP en komt niet bij een vergrendelde); KDE en X11 nog niet geprobeerd |
| Een vergrendelde computer ontgrendelen met een vingerafdruk op de kijker | ja als kijker (vingerafdruk of pincode; in een sessie met een Mac één keer per sessie, opnieuw na 5 minuten weg; een vergrendelde Linux-pc met een knop op zijn pagina) | ja als bron (typt het bewaarde wachtwoord op het inlogscherm via Scherm delen) en als kijker (Touch ID) | nee als kijker (Windows Hello heeft de `windows`-crate nodig, die er nog niet in zit); nee als bron (een vergrendelde Windows is nog niet te bereiken) | ja als bron (`loginctl unlock-session`, met de hand getest op Fedora 44 met GNOME 50); nee als kijker (Linux heeft geen vaste manier voor een vingerafdruk) |
| Wakker houden, ook met de klep dicht | nvt (een telefoon gaat niet dicht, en tijdens delen blijft zijn scherm aan) | ja (klep dicht met één keer het beheerderswachtwoord, en een scherm van software) | ja (klepactie van het energieplan op niets doen, teruggezet bij uit) | ja (`systemd-inhibit`; op KDE kan de klep toch slapen omdat KDE die zelf afhandelt) |
| Een andere computer op afstand wakker houden | ja (schakelaar op de pagina van een computer) | ja (knop op de pagina) | ja (knop op de pagina) | ja (knop op de pagina) |
| Tweede scherm (een computer maakt een scherm voor een ander apparaat, ook aan te vragen vanaf de computer) | kijker (raakt aan = klikken) | host (virtueel beeldscherm) en kijker | kijker, geen host (stuurprogramma nodig) | host onder Wayland (met aanraken, nooit gezien) en kijker |
| Bluetooth tussen apparaten zonder netwerk (klembord, meldingen) | wacht (telefoon) | wacht en zoekt | nee | wacht en zoekt (BlueZ, nooit tussen twee computers gezien) |
| Zeggen dat hij gaat slapen, zodat anderen "slaapt" tonen in plaats van "offline" | nvt | ja (houdt het slapen even op tot het gezegd is) | nog niet (kan met `PBT_APMSUSPEND`) | nog niet (kan met een delay-inhibitor van logind op `PrepareForSleep`) |
| Computer wakker maken (Wake on LAN) vanaf de telefoon | ja | doel | doel | doel |
| Zoek mijn telefoon | bron | ja | ja | ja |
| Openen op het apparaat dat verbonden is | ja (de lijst zet verbonden apparaten bovenaan) | ja | ja | ja |
| Muziek pauzeren tijdens een gesprek (telefoon belt: de computer pauzeert; computer belt: ook de telefoon) | pauzeert zelf (Android) | ja, beide kanten | telefoon belt: ja; computer belt: nee (nog geen herkenning van een gesprek op Windows) | idem |
| Sneltoetsen voor elke functie en vier vakjes naar keuze in het paneel | - | ja | nee (de plugin global-shortcut van Tauri ontbreekt nog) | nee (idem) |
| Wifi overnemen als dit apparaat geen netwerk heeft, en eigen wifi doorgeven | ja; doorgeven alleen met Shizuku (Android geeft het wachtwoord alleen aan de shell) | ja | ja | ja |
| Zoek mijn computer (geluid uit de eigen systeemgeluiden, laatst gezien met wifinaam) | ja (vraagt, met laatst gezien) | ja, beide kanten | ja, beide kanten | ja, beide kanten |
| Bijwerken | ja | ja | ja | ja als AppImage; een pakket van de distributie werkt de pakketbeheerder bij |
| Contacten van de telefoon in het zoeken van de computer, kiezen belt ze | bron (`sms.contacts`) | ja (Spotlight via Core Spotlight; nep-contacten gevonden met een `CSSearchQuery`, nooit met een echte telefoon) | - (zie hieronder) | ja: GNOME-zoeken (alleen met het .deb of .rpm, niet de AppImage) en KRunner; een test op een sessiebus staat klaar voor CI maar heeft nog niet gedraaid, nooit op een echt bureaublad |
| Apparaten, hun acties ("Klembord naar ...", "... zoeken", "Scherm uitbreiden naar ..."), gesprekken, klembordgeschiedenis, gedeelde bestanden en instellingen in het zoeken, elk met een eigen schakelaar (berichten en klembord eerst uit) | - (bron van de gesprekken) | ja (Core Spotlight; alles gevonden met een `CSSearchQuery` in de app, openen van Instellingen en het hoofdvenster nagekeken, nooit met een echt apparaat) | - (zie hieronder) | ja: dezelfde leverancier als de contacten, antwoord uit wat de app op dat moment heeft; zoeken en ids getest, nooit op een echt bureaublad |
| Batterijen van alle apparaten als ringen (zoals de widget Batterijen van iOS) | widget op het startscherm (Glance, Material You, schaalbaar, tik opent het apparaat; gezien op de emulator) | widget op het bureaublad (WidgetKit, klein, middel en groot; alleen als PNG gezien, zie onder) | in het paneel bij het systeemvak (geen widget, zie onder) | in het paneel bij het systeemvak (geen widget, zie onder) |
| De ringen bewegen: groen aan de lader met een eenmalige overgang, een draaiende vorm als het apparaat iets speelt | ja: groene lagen, een golf bij aansluiten en het groen dat zich terugtrekt bij loskoppelen, de cookie of klaver draait (op de emulator gezien) | groen icoon en ring, met een zachte overgang tussen twee versies van de widget; geen draaiende vorm: WidgetKit kent geen doorlopende animaties | ja, in het paneel: groen icoon, golf en terugtrekken, een vorm die draait achter het icoon van een ander apparaat dat speelt (niet voor deze computer zelf) | idem als Windows |
| Een horloge (Wear OS) koppelen, met meldingen, bellen, muziek, zoeken, batterijen, muis en stille slaap (zie `docs/WATCH.md`) | ja, bekeken (emulators, nog niet op de echte Xperia) | - | - | - |
| De horloge-app werkt zichzelf bij tot de versie van de telefoon-app, via de telefoon | ja | - | - | - |
| Het accu-logboek van het horloge: per uur wat Tandem deed (wekmomenten, verbinding, scannen, sensoren, scherm) naast wat de accu verloor, op het horloge zelf en als bestand om op te halen | - | - | - | - |
| Muziek pauzeren en computers vergrendelen als je in slaap valt (het horloge merkt het), met een vraag na een nacht waarin muziek doorspeelde | ja, de schakelaars | ontvangt (pauze, vergrendelen) | ontvangt (pauze, vergrendelen) | ontvangt (pauze, vergrendelen) |
| De hartslag van een dag aanwijzen voor tijd en slagen, en inzoomen op een deel van de dag | ja, schuiven met een vinger, zoomen met twee | ja, aanwijzen, knijpen op het trackpad en slepen; gebouwd, niet bekeken | ja, aanwijzen, knijpen of Ctrl en scrollen, slepen; bekeken met `mock.js` | ja, aanwijzen, knijpen of Ctrl en scrollen, slepen; bekeken met `mock.js` |
| Gezondheid als eigen pagina, geopend vanaf de pagina van het horloge, met een weg terug | ja, de pagina Gezondheid | ja, in het hoofdvenster | ja, in het hoofdvenster | ja, in het hoofdvenster |
| Gezondheid opent op een overzicht (de afgelopen nacht groot met de slaapscore, een kaart per deel) met een pagina per deel (slaap, activiteit, hart); keuzes, delen en je gegevens achter een tandwiel; uitleg achter een info-teken in een venster | ja, in de emulator bekeken met verzonnen gegevens | ja, bekeken in het debugvenster van Tandem Dev (`TANDEM_DEBUG_HEALTH=1`) | ja, met `mock.js` bekeken, licht en donker | ja, zelfde code als Windows |
| Een week terugbladeren op elke pagina van Gezondheid, en een maandkalender: slaap met een ring naar zeven uur, stappen met een ring naar het doel (gevuld als het gehaald is), hartslag als gemiddelde van de dag. De dagen komen uit de core (`health_range`) over alles wat het apparaat bewaart | ja, in de emulator bekeken | ja, bekeken in het debugvenster van Tandem Dev | ja, met `mock.js` bekeken | ja, zelfde code als Windows |
| Afgelopen nacht is de nieuwste slaap van minstens drie uur, zoals de core telt; kortere slaap is een dutje | ja | ja | ja | ja |
| De sterkte van zacht wekken instellen (10 tot 100% van de motor, standaard 40), alleen zichtbaar als zacht wekken aan staat. De telefoon bewaart het en geeft het met de wekker aan het horloge | ja, gebouwd | ja, gebouwd | ja, met `mock.js` bekeken | ja, zelfde code als Windows |
| Stappen per uur: het horloge houdt ze bij en stuurt ze live en met elke dag mee. De telefoon toont vandaag per uur bij Vandaag (een week terug weer per dag), de computers de laatste hele dag per uur | ja, in de emulator bekeken met het demo-horloge | ja, gebouwd | ja, met `mock.js` bekeken | ja, zelfde code als Windows |
| Het horlogekaartje op het beginscherm toont de afgelopen nacht en de stappen van vandaag (met een ring naar het doel) en heeft een pil voor zacht wekken | ja, in de emulator bekeken met een horloge uit de debug-demo | nog niet | nog niet | nog niet |
| Slaap en trainingen van het horloge bekijken. De telefoon kiest per apparaat wie ze krijgt, standaard niemand; uitzetten laat dat apparaat ze vergeten. De pagina Gezondheid is alleen gevuld met een gekoppeld horloge, of als ze op dat apparaat is aangezet | bron (schakelaar per apparaat) | ja, bekeken (emulator naar een aparte Tandem Dev) | ja, pagina alleen bekeken met `mock.js`, nooit op een echt toestel | ja, pagina alleen bekeken met `mock.js`, nooit op een echt toestel |
| Zacht wakker worden voor de wekker | ja, nog niet op echte nachten getoetst | kan niet: de wekker staat op de telefoon en het trillen is om je pols | kan niet, zelfde reden | kan niet, zelfde reden |
| Gezondheid exporteren als tabel | ja | ja | ja | ja |
| Importeren uit Health Connect | ja, nog niet met echte gegevens getest | kan niet: Health Connect bestaat alleen op Android | kan niet, zelfde reden | kan niet, zelfde reden |

## Wat er nog mist

Wat niet te bouwen is zonder toestel of stuurprogramma, en wat vraagt om een echte test:

- **De horloge-app bijwerken via een computer** kan niet: alleen de telefoon praat met het horloge. De computers werken zichzelf bij zoals altijd.
  Daarom zegt de rij Horloge-app op een computer alleen dat de telefoon hem bijhoudt, zonder versie: die hoort alleen de telefoon.
- **De back-up en het horloge**: wat de telefoon voor het horloge bewaart (muis aan, stil tijdens je slaap, zacht wakker worden, hartslag de hele dag, stappendoel, naam) zit in het deel van de telefoon. De muissnelheid, knijpen en vanzelf slaap herkennen staan alleen op het horloge en zitten er nog niet in.
- **Een horloge op een computer koppelen** kan niet zinvol: het horloge krijgt zijn meldingen, gesprekken en muziek van de telefoon en is daar het hele jaar binnen Bluetooth-bereik, een computer niet. Daarom staat de schakelaar voor wie slaap en trainingen krijgt alleen op de telefoon; de computers tonen ze.
- **Stappen en hartslag van vandaag op een computer**: alleen de telefoon hoort het horloge overdag. Een computer krijgt een dag als record zodra hij voorbij is, en toont dus de laatste hele dag. Het stappendoel bewaart de telefoon; een computer kan het daar veranderen.
 - **Het geluid van een telefoongesprek op de Mac** kan via Shizuku, niet via de Bluetooth-verbinding. De Bluetooth-kant is
   getest op 2026-11-04 op een MacBook met M2 Max (macOS 27) en de Xperia 1 VI (LineageOS 24, Android 17): het spraakkanaal (SCO) gaat niet open, macOS weigert
   het zelf (`SCO/eSCO reject (HOST_REJ_RESOURCES)`), en `IOBluetoothAddSCOAudioDevice` doet sinds 10.9 niets meer. De nieuwe weg leest het gespreksgeluid daarom
   in het Shizuku-proces (de shell heeft CAPTURE_AUDIO_OUTPUT, en sinds Android 14 CAPTURE_VOICE_COMMUNICATION_OUTPUT; de app wordt tijdens een gesprek gestild),
   stuurt het naar de Mac (stream 20), en stuurt de microfoon van de Mac terug via de gesprekslijn van de telefoon (stream 21, met MODIFY_PHONE_STATE van de shell),
   terwijl de telefoon-microfoon gedempt wordt. Getest op 2026-12-08 nog niet op een echt toestel; de代码 bouwt en compileert. Linux (BlueZ met PipeWire) is de plek
   waar het los van Tandem misschien wel kan, dat is nog niet nagekeken.
  Met `IOBluetoothHandsFreeDevice` krijgt de Mac een echte handsfree-verbinding: de telefoon maakt hem zijn actieve headset en meldt signaal, batterij en gesprek. Het
  spraakkanaal (SCO) gaat niet open. Vraagt de telefoon erom, dan weigert macOS het zelf (`SCO/eSCO reject (HOST_REJ_RESOURCES) ... SCO connect-accept declined` in de log
  van bluetoothd); vraagt de Mac erom, dan geven `connectSCO` en `transferAudioToComputer` meteen `kIOReturnUnsupported` (0xE00002C7), zonder dat het bluetoothd bereikt. `IOBluetoothAddSCOAudioDevice` doet sinds macOS 10.9 niets meer, en PhoneBridge (github.com/hari157/PhoneBridge) vond op macOS 27 dezelfde weigering. Android laat apps ook niet bij
  gespreksgeluid (`VOICE_CALL` is voor systeemapps, `AudioPlaybackCapture` slaat telefonie over). Daarom heeft het belkaartje geen knop om het geluid te verplaatsen: een
  knop die niets doet wordt nooit getoond. Linux (BlueZ met PipeWire) is de plek waar het misschien wel kan, dat is nog niet nagekeken.
- **Windows**: een scherm voor een ander apparaat maken (een stuurprogramma voor een virtueel beeldscherm, eenmalig met beheerdersrechten), Bluetooth
  tussen apparaten (WinRT), het hotspotverzoek aan de telefoon (en daarmee de hotspot per telefoon en de melding bij een nieuwe: ze hebben
  geen naam en wachtwoord van een telefoon om te onthouden en geen verbinding om te melden dat die mislukt; die komen mee als het verzoek er is, met
  de beslissingen van `HotspotRules` als voorbeeld en het bericht `HotspotMsg::Name` dat de kern al levert). En alles nalopen op een echte Windows-pc: dat is nooit gedaan.
- **Linux**: het hotspotverzoek aan de telefoon (de Bluetooth-kant is er; de hotspot per telefoon en de melding bij een nieuwe komen daarmee mee, zie Windows), de gedeelde muis als hoofd onder X11 (`XInput2` met grabs), en
  Bluetooth, tweede scherm, bediening onder Wayland en de melding bij slechte verbinding nalopen op de echte laptop.
- **Overal**: Windows en Linux moeten dezelfde functies als de Mac kunnen aanbieden, niet alleen tonen: geluid van een computer naar een andere
  computer en Invoegen vanaf telefoon als bron voor een andere computer.
- **Virtuele geluidsapparaten op Windows** (Tandem Speaker en Tandem Microphone): kan niet zonder kernel-driver. Windows laat een
  app geen eigen geluidsapparaat maken; daarvoor is een audio-driver (WDM/AVStream) nodig die Microsoft ondertekent, met een EV-certificaat
  en het Hardware Dev Center. Telefoon als uitvoer werkt op Windows daarom met de loopback van de eigen uitvoer zoals voorheen, en
  Telefoon als microfoon is grijs en zegt dat bij gebruik.
- **AirPlay-ontvanger op de Mac**: bouwt Tandem niet. macOS heeft sinds versie 12 een eigen AirPlay-ontvanger (Systeeminstellingen ›
  Algemeen › AirDrop en Handoff) en Tandem vraagt macOS 26, dus elke Mac met Tandem heeft hem. Een tweede ontvanger ernaast zou dezelfde
  Mac twee keer in het AirPlay-menu zetten. In Instellingen › Geluid en muziek staat een rij die de plek in Systeeminstellingen opent.
- **AirPlay 2 en scherm spiegelen naar Tandem**: niet gebouwd. AirPlay 2 vraagt een klok op UDP-poort 319 en 320, die een Android-app
  zonder root niet mag openen. Spiegelen kan alleen met een nagebouwde FairPlay, waarvan de juridische status onduidelijk is. Zie
  `docs/AIRPLAY.md`.
- **Mac als Bluetooth-luidspreker**: kan niet. macOS biedt geen A2DP sink aan: een Mac speelt geen geluid af dat een telefoon over
  Bluetooth stuurt, en een app kan dat profiel niet zelf aanbieden. Het geluid van een telefoon zonder Shizuku komt daar dus met de
  vraag over schermopname, zoals voorheen.
- De Mac-functies die aan macOS zelf vastzitten horen er niet bij: het menu Diensten, het Controlecentrum, het AirDrop-knopje.
- **Contacten in het zoeken van Windows** kan niet: het zoeken van het Startmenu toont apps, instellingen, bestanden en het web, en heeft
  geen manier voor een app om eigen resultaten te geven (de zoekconnectors van Windows 7 werken alleen in de Verkenner). Een bestand per
  contact in een geïndexeerde map zou als document verschijnen, niet als iemand die je belt. Op Windows haalt Tandem de lijst dus niet op;
  bellen gaat met de knop Bellen op de pagina van de telefoon, waar een naam ook werkt. Om dezelfde reden staan apparaten, acties, gesprekken,
  het klembord, gedeelde bestanden en instellingen van Tandem niet in het zoeken van Windows: alles staat in het venster van Tandem zelf.
- **Linux, GNOME**: GNOME leest zoekleveranciers alleen uit `/usr/share/gnome-shell/search-providers`, niet uit de map van de gebruiker. Het
  .deb en .rpm zetten het bestand daar; de AppImage kan dat niet, KRunner werkt er wel mee. Een nieuwe leverancier ziet GNOME pas na opnieuw
  inloggen.
- **Batterijwidget**: Windows heeft geen widgets op het bureaublad, en het Widgets-bord van Windows 11 neemt alleen widgets van een verpakte app
  (MSIX met een widgetprovider), wat Tandem niet is. GNOME heeft geen widgets op het bureaublad. KDE Plasma zou een plasmoid kunnen hebben, die is
  er niet. Daarom staan de ringen op Windows en Linux in het paneel bij het systeemvak, met een klik naar het apparaat. Op de Mac zit de widget in
  dezelfde extensie als de knoppen van het Controlecentrum; die extensie staat bij het systeem ingeschreven (`pluginkit`), maar of macOS een widget
  laadt van een app met het eigen certificaat (geen Apple Developer ID) is nooit gezien, net als de knoppen.
- **De kant opnieuw zoeken na een duw tegen de rand** kan onder Linux (Wayland) niet: de InputCapture-portal meldt alleen de randen waar een
  scherm staat. Een barrière op een lege rand laat GNOME de muis pakken, en dan valt een sleep in Bestanden weg (zie `capture.rs`). Verplaatst,
  de muis aan en verbinden werken daar wel.
- **Een verplaatste computer** zegt dat niet: een Mac geeft apps geen bewegingssensor, en Windows en Linux hebben er gewoonlijk geen. Alleen de
  telefoon zegt het, met de sensor voor significante beweging en waar hij die heeft de sensor voor oppakken. De eerste is gemaakt voor lopen
  en mist misschien een telefoon die alleen over het bureau schuift; dan vangt de duw tegen de rand het op. Een telefoon hoort de stille
  sweeps alleen met Tandem in beeld (Android geeft de microfoon niet in de achtergrond, zie `SideListener`), dus hij zegt het alleen dan.
- **Geluidsstand**: alleen een telefoon heeft een belstand, dus de knop staat op de pagina van een telefoon en een computer ontvangt hem niet.
  Niet storen vraagt op de telefoon toegang in de systeeminstellingen; zonder die toegang slaat de knop die stap over en zegt waarom.
- **Screenshots naar het klembord**: Android heeft sinds versie 14 een melding voor een screenshot (`ScreenCaptureCallback`), maar alleen voor een
  scherm van de app zelf terwijl die vooraan staat, en zonder het plaatje. Tandem kijkt daarom in MediaStore, met de toestemming voor foto's; met
  alleen toegang tot een paar gekozen foto's ziet het een nieuwe screenshot niet. Op de Mac schrijft macOS het bestand pas weg als het
  zwevende miniatuurtje verdwijnt (zo'n 5 seconden), dus met dat miniatuurtje aan komt de screenshot pas dan aan; zonder (Cmd-Shift-5,
  Opties) meteen. Op Android houdt het klembord alleen een link vast, dus daar blijft het plaatje als bestand in de eigen map van Tandem tot
  het volgende plaatje of tekst binnenkomt, en hooguit een uur (Android wist het klembord dan zelf ook).
