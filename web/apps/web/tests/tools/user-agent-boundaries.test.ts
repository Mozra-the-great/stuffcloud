import { describe, expect, it } from 'vitest';
import { parseUserAgent } from '../../src/tools/user-agent/user-agent.ts';

// One case per rule of the parser: every table row of the source is read once with a version of
// several parts (so a version cut after its first character shows), and once behind text that
// would turn a rule without its anchor or its word boundary into a match (mutation testing, #162).

const VERSION = '12.34.5';
const CHROME = 'AppleWebKit/537.36 (KHTML, like Gecko) Chrome/119.0.0.0 Safari/537.36';

/** A crawler-like word in front: when a bot rule fails, the generic bot rule finds this one. */
const DECOY_BOT = 'zzbot/9.9';

function named(ua: string): string | undefined {
  const browser = parseUserAgent(ua).browser;
  return browser === undefined ? undefined : `${browser.name} ${browser.version ?? '-'}`;
}

describe('crawler rules: name, version and the bot type', () => {
  it.each([
    ['Googlebot-Image/1.0', 'Googlebot', '1.0'],
    ['Googlebot-Video/' + VERSION, 'Googlebot', VERSION],
    ['Googlebot/' + VERSION, 'Googlebot', VERSION],
    ['AdsBot-Google/' + VERSION, 'Googlebot', VERSION],
    ['Mediapartners-Google/' + VERSION, 'Googlebot', VERSION],
    ['Googlebot', 'Googlebot', undefined],
    ['Google-InspectionTool/' + VERSION, 'Google-InspectionTool', VERSION],
    ['bingbot/' + VERSION, 'Bingbot', VERSION],
    ['Slurp', 'Yahoo! Slurp', undefined],
    ['DuckDuckBot/' + VERSION, 'DuckDuckBot', VERSION],
    ['Baiduspider/' + VERSION, 'Baiduspider', VERSION],
    ['YandexBot/' + VERSION, 'YandexBot', VERSION],
    ['YandexImages/' + VERSION, 'YandexBot', VERSION],
    ['YandexDirect/' + VERSION, 'YandexBot', VERSION],
    ['facebookexternalhit/' + VERSION, 'facebookexternalhit', VERSION],
    ['Twitterbot/' + VERSION, 'Twitterbot', VERSION],
    ['LinkedInBot/' + VERSION, 'LinkedInBot', VERSION],
    ['Slackbot/' + VERSION, 'Slackbot', VERSION],
    ['Slackbot-LinkExpanding/' + VERSION, 'Slackbot', VERSION],
    ['Slack-ImgProxy/' + VERSION, 'Slackbot', VERSION],
    ['Applebot/' + VERSION, 'Applebot', VERSION],
    ['GPTBot/' + VERSION, 'GPTBot', VERSION],
    ['ClaudeBot/' + VERSION, 'ClaudeBot', VERSION],
    ['CCBot/' + VERSION, 'CCBot', VERSION],
    ['PerplexityBot/' + VERSION, 'PerplexityBot', VERSION],
    ['AhrefsBot/' + VERSION, 'AhrefsBot', VERSION],
    ['SemrushBot/' + VERSION, 'SemrushBot', VERSION],
    ['Bytespider', 'Bytespider', undefined],
    ['PetalBot', 'PetalBot', undefined],
    ['UptimeRobot/' + VERSION, 'UptimeRobot', VERSION],
    ['Discordbot/' + VERSION, 'Discordbot', VERSION],
    ['TelegramBot', 'TelegramBot', undefined],
  ] as const)('%s', (token, name, version) => {
    const expected = { name, version };
    for (const ua of [
      token,
      `Mozilla/5.0 (compatible; ${token}; +https://bot.example/info)`,
      `${DECOY_BOT} ${token}`,
    ]) {
      const info = parseUserAgent(ua);
      expect(info.browser, ua).toEqual(expected);
      expect(info.device.type, ua).toBe('bot');
    }
  });

  it('takes a crawler name that no rule lists, with its version', () => {
    expect(parseUserAgent('Mozilla/5.0 (compatible; ExampleCrawler/2.5.1)').browser).toEqual({
      name: 'ExampleCrawler',
      version: '2.5.1',
    });
    expect(parseUserAgent('Mozilla/5.0 (compatible; examplespider)').browser).toEqual({
      name: 'examplespider',
      version: undefined,
    });
  });

  it('has no version when the rule has no group or an empty one', () => {
    expect(parseUserAgent('Mozilla/5.0 (compatible; TelegramBot)').browser?.version).toBe(
      undefined,
    );
    expect(parseUserAgent('Mozilla/5.0 (compatible; Bytespider; spider-feedback)').browser).toEqual(
      { name: 'Bytespider', version: undefined },
    );
  });
});

describe('library rules: they start the string', () => {
  it.each([
    ['curl/' + VERSION, 'curl', VERSION],
    ['Wget/' + VERSION, 'Wget', VERSION],
    ['HTTPie/' + VERSION, 'HTTPie', VERSION],
    ['python-requests/' + VERSION, 'python-requests', VERSION],
    ['Python-urllib/' + VERSION, 'Python urllib', VERSION],
    ['Python/3.11 aiohttp/' + VERSION, 'aiohttp', VERSION],
    ['Go-http-client/' + VERSION, 'Go http client', VERSION],
    ['node-fetch/' + VERSION, 'node-fetch', VERSION],
    ['axios/' + VERSION, 'axios', VERSION],
    ['undici', 'undici', undefined],
    ['okhttp/' + VERSION, 'okhttp', VERSION],
    ['Apache-HttpClient/' + VERSION, 'Apache HttpClient', VERSION],
    ['Java/1.8.0_292', 'Java', '1.8.0_292'],
    ['libwww-perl/' + VERSION, 'libwww-perl', VERSION],
    ['PostmanRuntime/' + VERSION, 'PostmanRuntime', VERSION],
    ['insomnia/' + VERSION, 'Insomnia', VERSION],
    ['Dart/' + VERSION, 'Dart', VERSION],
    ['Lynx/' + VERSION, 'Lynx', VERSION],
  ] as const)('%s', (ua, name, version) => {
    const info = parseUserAgent(ua);
    expect(info.browser).toEqual({ name, version });
    expect(info.device.type).toBe('library');
    // The same word behind other text is not a library.
    const behind = parseUserAgent(`Mozilla/5.0 (X11; Linux x86_64) ${ua}`);
    expect(behind.device.type).toBe('desktop');
    expect(behind.browser?.name).not.toBe(name);
  });

  it('reads the library name in any case', () => {
    expect(named('CURL/8.4.0')).toBe('curl 8.4.0');
    expect(named('Undici')).toBe('undici -');
  });

  it('does not take undici for a library when something follows it', () => {
    expect(parseUserAgent('undici/1.0').device.type).not.toBe('library');
  });
});

describe('browser rules that survived without a case of their own', () => {
  it('names the apps and their versions', () => {
    expect(named(`Mozilla/5.0 (Windows NT 10.0) ${CHROME} DuckDuckGo/${VERSION}`)).toBe(
      `DuckDuckGo ${VERSION}`,
    );
    expect(
      named(`Mozilla/5.0 (Linux; Android 13; Pixel 7) ${CHROME} MicroMessenger/${VERSION}`),
    ).toBe(`WeChat ${VERSION}`);
  });

  it('reads old Opera only at the start of the string', () => {
    const presto = 'Opera/9.80 (Windows NT 6.1) Presto/2.12.388 Version/12.16';
    expect(named(presto)).toBe('Opera 12.16');
    expect(named(`Foo ${presto}`)).toBeUndefined();
    expect(named('Opera/9.50 (Windows NT 5.1)')).toBe('Opera 9.50');
    expect(named('Foo Opera/9.50 (Windows NT 5.1)')).toBeUndefined();
  });

  it('keeps a long version of Opera and Trident whole', () => {
    // A version part that is cut short would leave the rest of the digits to the lazy gap, which is
    // limited: these strings need the version to be matched to its end.
    const zeros = '0'.repeat(150);
    expect(named(`Opera/9.${zeros} (Windows NT 6.1) Version/12.16`)).toBe('Opera 12.16');
    const longZeros = '0'.repeat(300);
    expect(named(`Mozilla/5.0 (Windows NT 6.1; Trident/7.${longZeros}; rv:11.0)`)).toBe(
      'Internet Explorer 11.0',
    );
  });

  it('reads the engine of Internet Explorer 11 from rv', () => {
    expect(named('Mozilla/5.0 (Windows NT 10.0; Trident/7.0; rv:11.0) like Gecko')).toBe(
      'Internet Explorer 11.0',
    );
  });

  it('calls an iPhone web view without Safari an iOS web view, and only that', () => {
    const view = 'Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15';
    expect(named(`${view} (KHTML, like Gecko) Mobile/15E148`)).toBe('iOS WebView -');
    expect(named(`${view} (KHTML, like Gecko) Mobile/15E148 Safari/604.1`)).toBeUndefined();
    // Needs both words: "Mobile" without AppleWebKit, and AppleWebKit without "Mobile".
    expect(named('Mozilla/5.0 (Example) Mobile/15E148')).toBeUndefined();
    expect(named('Mozilla/5.0 (Example) AppleWebKit/605.1.15 (KHTML, like Gecko)')).toBeUndefined();
  });
});

describe('engine', () => {
  const engine = (ua: string): string | undefined => {
    const found = parseUserAgent(ua).engine;
    return found === undefined ? undefined : `${found.name} ${found.version ?? '-'}`;
  };

  it('needs Gecko, Firefox and no AppleWebKit for Gecko', () => {
    expect(engine('Mozilla/5.0 (X11; Linux x86_64; rv:109.0) Gecko/20100101 Firefox/119.0')).toBe(
      'Gecko 109.0',
    );
    // Gecko without Firefox, and Firefox without Gecko, are no Gecko.
    expect(engine('Mozilla/5.0 (X11; Linux x86_64) Gecko/20100101 Example/1.0')).toBeUndefined();
    expect(engine('Mozilla/5.0 (X11; Linux x86_64) Firefox/119.0')).toBeUndefined();
    // With AppleWebKit in the string it is not Gecko either.
    expect(engine(`Mozilla/5.0 (X11; Linux x86_64) ${CHROME} Gecko/20100101 Firefox/119.0`)).toBe(
      'Blink 119.0.0.0',
    );
  });

  it('takes the version of Firefox when there is no rv, and none when that is empty', () => {
    expect(engine('Mozilla/5.0 (X11; Linux x86_64) Gecko/20100101 Firefox/119.0')).toBe(
      'Gecko 119.0',
    );
    expect(engine('Mozilla/5.0 (X11; Linux x86_64) Gecko/20100101 Firefox/')).toBe('Gecko -');
  });

  it('calls everything on an iPhone, iPad or iPod WebKit, even when it says Chrome', () => {
    expect(
      engine(
        'Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Chrome/119.0.0.0 Mobile/15E148 Safari/604.1',
      ),
    ).toBe('WebKit 605.1.15');
  });

  it('needs AppleWebKit for Blink', () => {
    expect(
      engine('Mozilla/5.0 (X11; Linux x86_64) Chrome/119.0.0.0 Safari/537.36'),
    ).toBeUndefined();
    expect(engine(`Mozilla/5.0 (X11; Linux x86_64) ${CHROME}`)).toBe('Blink 119.0.0.0');
  });
});

describe('operating system', () => {
  const os = (ua: string): string | undefined => {
    const found = parseUserAgent(ua).os;
    return found === undefined ? undefined : `${found.name} ${found.version ?? '-'}`;
  };

  it('reads an iOS version from "like Mac OS X" even when no device is named', () => {
    expect(os('Mozilla/5.0 (CPU OS 15_4 like Mac OS X) AppleWebKit/605.1.15')).toBe('iOS 15.4');
  });

  it('reads the PlayStation version with a space, a slash, a dot, or none', () => {
    expect(os('Mozilla/5.0 (PlayStation 4 11.00) AppleWebKit/605.1.15')).toBe('PlayStation 4');
    expect(os('Mozilla/5.0 (PlayStation; PlayStation/2.50)')).toBe('PlayStation 2.50');
    expect(os('Mozilla/5.0 (PlayStation.5)')).toBe('PlayStation .5');
    expect(os('Mozilla/5.0 (PlayStation)')).toBe('PlayStation -');
  });

  it.each([
    ['Nintendo Switch', 'Nintendo Switch'],
    ['Nintendo 3DS', 'Nintendo 3DS'],
    ['Nintendo Wii U', 'Nintendo Wii U'],
    ['Nintendo WiiU', 'Nintendo WiiU'],
    ['Nintendo DSi', 'Nintendo DSi'],
  ])('writes %s as one name', (text, name) => {
    expect(os(`Mozilla/5.0 (${text}) AppleWebKit/601.6 (KHTML, like Gecko)`)).toBe(`${name} -`);
  });

  it('keeps an unknown Windows NT version as it is', () => {
    expect(os('Mozilla/5.0 (Windows NT 11.5; Win64; x64)')).toBe('Windows 11.5');
  });

  it.each([
    ['Ubuntu', 'Ubuntu/22.04', 'Ubuntu 22.04'],
    ['Ubuntu', 'Ubuntu', 'Ubuntu -'],
    ['Fedora', 'Fedora/' + VERSION, 'Fedora ' + VERSION],
    ['Debian', 'Debian/' + VERSION, 'Debian ' + VERSION],
    ['Debian', 'Debian', 'Debian -'],
    ['openSUSE', 'openSUSE/' + VERSION, 'openSUSE ' + VERSION],
    ['openSUSE', 'SUSE/' + VERSION, 'openSUSE ' + VERSION],
    ['CentOS', 'CentOS/' + VERSION, 'CentOS ' + VERSION],
    ['CentOS', 'CentOS', 'CentOS -'],
    ['Red Hat', 'Red Hat/' + VERSION, 'Red Hat ' + VERSION],
    ['Red Hat', 'Red Hat', 'Red Hat -'],
    ['Linux Mint', 'Mint/' + VERSION, 'Linux Mint ' + VERSION],
    ['Linux Mint', 'Mint', 'Linux Mint -'],
    ['Gentoo', 'Gentoo', 'Gentoo -'],
    ['FreeBSD', 'FreeBSD amd64', 'FreeBSD -'],
    ['OpenBSD', 'OpenBSD amd64', 'OpenBSD -'],
    ['NetBSD', 'NetBSD amd64', 'NetBSD -'],
  ])('knows %s from %s', (_name, token, expected) => {
    const ua = `Mozilla/5.0 (X11; ${token}) Gecko/20100101 Firefox/119.0`;
    expect(os(ua)).toBe(expected);
    // Every distribution runs a desktop browser.
    expect(parseUserAgent(ua).device).toEqual({
      type: 'desktop',
      vendor: undefined,
      model: undefined,
    });
  });
});

describe('CPU', () => {
  const cpu = (text: string): string | undefined => parseUserAgent(`Mozilla/5.0 (${text})`).cpu;

  it('reads every spelling of ARM', () => {
    expect(cpu('Linux; armv7l')).toBe('ARM');
    expect(cpu('Linux; armv10')).toBe('ARM');
    expect(cpu('Linux; armv7')).toBe('ARM');
    expect(cpu('Linux; armeabi-v7a')).toBe('ARM');
    expect(cpu('Linux; armeabiv7a')).toBe('ARM');
    expect(cpu('Linux; armeabi')).toBe('ARM');
    expect(cpu('Windows NT 10.0;ARM;')).toBe('ARM');
    expect(cpu('Windows NT 10.0;  ARM)')).toBe('ARM');
    expect(cpu('Windows NT 10.0; ARM;')).toBe('ARM');
    expect(cpu('Linux; armvx')).toBeUndefined();
  });
});

describe('Android model and vendor', () => {
  const android = (middle: string): { model: string | undefined; vendor: string | undefined } => {
    const { device } = parseUserAgent(
      `Mozilla/5.0 (Linux; ${middle}) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/119.0.0.0 Mobile Safari/537.36`,
    );
    return { model: device.model, vendor: device.vendor };
  };

  it('finds the model after "Android;" without a version too', () => {
    expect(android('Android; Pixel 7')).toEqual({ model: 'Pixel 7', vendor: 'Google' });
  });

  it('skips a locale of two letters, with or without a region', () => {
    expect(android('Android 4.4; de; GT-I9300').model).toBe('GT-I9300');
    expect(android('Android 4.4; en-us; GT-I9300').model).toBe('GT-I9300');
    expect(android('Android 4.4; de_DE; GT-I9300').model).toBe('GT-I9300');
  });

  it('skips empty parts', () => {
    expect(android('Android 13; ; Pixel 7').model).toBe('Pixel 7');
    expect(android('Android 13;; Pixel 7').model).toBe('Pixel 7');
  });

  it('cuts the build marker and the SAMSUNG prefix', () => {
    expect(android('Android 13; Pixel 7 Build/TQ1A.230205.002').model).toBe('Pixel 7');
    expect(android('Android 13; Pixel 7   Build/TQ1A').model).toBe('Pixel 7');
    expect(android('Android 13; SAMSUNG SM-G991B').model).toBe('SM-G991B');
    expect(android('Android 13; samsung  SM-G991B').model).toBe('SM-G991B');
    expect(android('Android 13; Foo SAMSUNG Bar').model).toBe('Foo SAMSUNG Bar');
  });

  it('drops a model that still holds a slash', () => {
    expect(android('Android 13; Pixel/7').model).toBeUndefined();
    // The build marker is cut to the end of the segment, not across a line break.
    expect(android('Android 13; Pixel 7 Build/TQ1A\nfoo').model).toBeUndefined();
  });

  // Each vendor rule: a model it knows, and the same model behind other text (the rules start the
  // model).
  it.each([
    ['SM-G991B', 'Samsung'],
    ['GT-I9300', 'Samsung'],
    ['SCH-I545', 'Samsung'],
    ['SGH-T999', 'Samsung'],
    ['SHV-E210S', 'Samsung'],
    ['Galaxy S5', 'Samsung'],
    ['Pixel 7', 'Google'],
    ['Nexus 5', 'Google'],
    ['Redmi Note 11', 'Xiaomi'],
    ['POCO F3', 'Xiaomi'],
    ['Mi 9T', 'Xiaomi'],
    ['MI 8', 'Xiaomi'],
    ['M2101K6G', 'Xiaomi'],
    ['HUAWEI P30', 'Huawei'],
    ['HONOR 50', 'Honor'],
    ['OnePlus 9', 'OnePlus'],
    ['ONEPLUS A6000', 'OnePlus'],
    ['moto g(30)', 'Motorola'],
    ['Motorola One', 'Motorola'],
    ['XT2113-3', 'Motorola'],
    ['Nokia 7.2', 'Nokia'],
    ['Xperia 1 III', 'Sony'],
    ['Sony Z3', 'Sony'],
    ['SO-51A', 'Sony'],
    ['SOV43', 'Sony'],
    ['XQ-AT52', 'Sony'],
    ['LG-H850', 'LG'],
    ['LM-G820', 'LG'],
    ['LGE Nexus', 'LG'],
    ['CPH2211', 'OPPO'],
    ['OPPO Find X', 'OPPO'],
    ['vivo 1901', 'vivo'],
    ['RMX3085', 'realme'],
    ['realme 8', 'realme'],
    ['ASUS_X00TD', 'ASUS'],
    ['ZenFone 8', 'ASUS'],
    ['Lenovo TB-X606F', 'Lenovo'],
    ['Fairphone 4', 'Fairphone'],
    ['KFTRWI', 'Amazon'],
    ['Kindle Fire', 'Amazon'],
  ])('%s is made by %s', (model, vendor) => {
    expect(android(`Android 13; ${model}`).vendor).toBe(vendor);
    expect(android(`Android 13; zz ${model}`).vendor).toBeUndefined();
  });

  it('keeps the edges of the vendor rules', () => {
    // The Xiaomi model code ends the model; the Motorola code has four digits; the Sony codes a digit.
    expect(android('Android 13; M2101K6Gxyz').vendor).toBeUndefined();
    expect(android('Android 13; XT12').vendor).toBeUndefined();
    expect(android('Android 13; XT1234').vendor).toBe('Motorola');
    expect(android('Android 13; SO-A1').vendor).toBeUndefined();
    expect(android('Android 13; SOVA1').vendor).toBeUndefined();
    expect(android('Android 13; KFA').vendor).toBeUndefined();
    expect(android('Android 13; KFABCDEF').vendor).toBeUndefined();
  });
});

describe('device', () => {
  it('reads a Samsung smart TV with or without the hyphen', () => {
    const tv = (word: string): string =>
      `Mozilla/5.0 (SMART-TV; Linux; Tizen 5.0) AppleWebKit/537.36 (KHTML, like Gecko) ${word}`;
    expect(parseUserAgent(tv('SmartTV')).device).toEqual({
      type: 'tv',
      vendor: 'Samsung',
      model: undefined,
    });
    for (const word of ['SMART-TV', 'SmartTV']) {
      expect(parseUserAgent(`Mozilla/5.0 (Linux; Tizen 5.0) ${word} Safari`).device).toEqual({
        type: 'tv',
        vendor: 'Samsung',
        model: undefined,
      });
    }
    // Without Tizen the vendor is not known.
    expect(parseUserAgent('Mozilla/5.0 (Linux) SmartTV Safari').device).toEqual({
      type: 'tv',
      vendor: undefined,
      model: undefined,
    });
  });

  it('calls KaiOS a phone even when the string does not say "Mobile"', () => {
    expect(
      parseUserAgent('Mozilla/5.0 (Linux; U; KaiOS/2.5) Gecko/48.0 Firefox/48.0').device,
    ).toEqual({ type: 'mobile', vendor: undefined, model: undefined });
  });
});
