# Makes the website in all its languages. Run it after a page, a script or a table was changed:
#   perl tools/website/make.pl                              all pages again, for the address they have now
#   perl tools/website/make.pl https://www.example.org/     the same for another address
#   perl tools/website/make.pl --lacks de                   the texts that German does not have yet, with their numbers
#   perl tools/website/make.pl --fill de file.txt           puts lines like "12 Datei" into the German table
#
# The English pages in website/ are the templates. They are edited by hand, and this script only writes into them what depends on
# the address and on the other languages: canonical links, hreflang, preview tags, structured data and the menu of languages.
# From each table tools/website/texts/<code>.txt it makes website/<code>/, all of it, so nothing is edited there.
# In a table, a line of English is followed by its translation behind a tab; "=" says that it stays as it is.
# <1> and </1> stand for a tag of the page, such as a link, and {} in a script's text for a figure or a name ({0} is the first one).
use strict; use warnings; use utf8; use open ':std', ':encoding(UTF-8)'; use File::Basename; use File::Path "make_path"; use JSON::PP;
chdir dirname(__FILE__) . '/../../website' or die "no website folder\n";
my $json = JSON::PP->new->canonical->pretty->indent_length(1);
sub slurp { local $/; open my $h, '<:encoding(UTF-8)', $_[0] or die "$_[0]: $!\n"; <$h> }
# Only what changed is written, as the sitemap names the day of the last change.
sub spit { my ($file, $text) = @_; return if -f $file && slurp($file) eq $text; make_path(dirname($file)); open my $h, '>:encoding(UTF-8)', $file or die "$file: $!\n"; print $h $text; close $h; our $written++ }
sub plain { my $t = shift; $t =~ s/<[^>]+>//g; $t =~ s/&amp;/&/g; $t }

# --- The languages and their tables ---

my ($job, @more) = @ARGV; $job //= '';
my @langs = ({ code => 'en', name => 'English', dir => 'ltr', at => '', texts => {} });
for my $file (sort glob '../tools/website/texts/*.txt') {
  my ($code) = $file =~ /([\w-]+)\.txt$/; my %l = (code => $code, lang => $code, dir => 'ltr', at => "$code/", texts => {}, digits => '', marks => '', head => '');
  my ($part, $english);
  for (split /\r?\n/, slurp($file)) {
    if (!defined $part && !/^\[/) { $l{head} .= "$_\n"; $l{$1} = $2 if /^(name|lang|dir|locale|digits|marks): *(.+?) *$/ }
    elsif (/^\[(.+)\]$/) { $part = $1 }
    elsif (/^\t(.*\S)/) { die "$file: a translation without its English: $1\n" unless defined $english; $l{texts}{$part}{$english} = $1; undef $english }
    elsif (/\S/) { $english = $_ }
  }
  $l{name} or die "$file: the first lines need \"name: \", the language in its own words\n";
  push @langs, \%l;
}
my ($l, $place);   # the language and the page at work

# --- The texts of a page ---

my @texts; my %places;   # every English text in the order of the pages, and the pages it is on
my $harvest = 0; my (%lacks, %used);
sub same_tags { my @t = map { join ' ', sort $_ =~ /<\/?\w+\/?>|\{\d?\}/g } @_; s/\{\d?\}/{}/g for @t; join(' ', sort split / /, $t[0]) eq join(' ', sort split / /, $t[1]) }
sub tr_ {
  my $english = shift; my $key = $english =~ s/\s+/ /gr;
  if ($harvest) { push @texts, $key unless $places{$key}; $places{$key}{$place} = 1; return $english }
  return $english if $l->{code} eq 'en';
  for my $part ($place, 'everywhere') {
    my $t = $l->{texts}{$part}{$key} // next; $used{$l->{code}}{$part}{$key} = 1;
    return $key if $t eq '=';
    die "$l->{code}: other tags or places than in the English:\n  $key\n  $t\n" unless same_tags($key, $t);
    return $t;
  }
  $lacks{$l->{code}}{$key} = 1; $english;
}
# "digits" at the top of a table are the ten of the language, and "marks" its signs for the decimals and the thousands.
sub figures { my $t = shift; my @d = split //, $l->{digits} // ''; my @m = split //, $l->{marks} // '';
  $t =~ s/(\d)([.,])(?=\d)/$1 . $m[$2 eq '.' ? 0 : 1]/ge if @m; $t =~ s/([0-9])/$d[$1]/g if @d; $t }

my %block = map { $_ => 1 } qw(html head body header footer main nav section article aside div p h1 h2 h3 h4 ul ol li dl dt dd table tr td th figure figcaption form fieldset legend details summary video canvas picture title noscript);
my %void = map { $_ => 1 } qw(meta link img br input source base hr wbr path rect circle ellipse stop use);
sub parse {
  my ($tokens, $until) = @_; my @kids;
  while (defined(my $t = shift @$tokens)) {
    if ($t =~ /^<\/([\w-]+)/) { die "$place: </$1> where </$until> should be\n" if $1 ne $until; return (\@kids, $t) }
    if ($t =~ /^<([a-z][\w-]*)/ && $t !~ /^<(?:script|svg)\b/ && !$void{$1}) { my $tag = $1; my ($in, $close) = parse($tokens, $tag); push @kids, { tag => $tag, open => $t, in => $in, close => $close, block => $block{$tag} || grep({ $_->{block} } @$in) ? 1 : 0 } }
    elsif ($t =~ /^</) { my ($tag) = $t =~ /^<([a-z]+)/; push @kids, { raw => $t, block => !$tag || $tag !~ /^(?:img|br|svg|input|wbr)$/ ? 1 : 0 } }
    else { push @kids, { text => $t, block => 0 } }
  }
  die "$place: $until is not closed\n" if $until; (\@kids, '');
}
sub words { join '', map { $_->{text} // ($_->{in} ? words(@{ $_->{in} }) : '') } @_ }
sub letter { my ($text) = @_; $text =~ s/%0D%0A/\n/g; $text =~ s/((?:%[0-9A-F]{2})+)/my $b = $1; $b =~ s,%(..),chr hex $1,ge; utf8::decode($b); $b/ge; $text =~ s/&amp;/&/g;
  $text = join "\n", map { my ($line, $end) = /^(.*?)(\s*)$/; $line =~ /\p{L}/ ? tr_($line) . $end : $_ } split /\n/, $text, -1;
  utf8::encode($text); $text =~ s/\n/\r\n/g; $text =~ s/([^\w.~-])/sprintf '%%%02X', ord $1/gea; $text }
# What a tag shows or tells: the words of a picture, of a button without words, and the letters that are begun on the contact page.
sub tag {
  my $t = shift;
  $t =~ s/(\s(?:alt|title|aria-label|aria-valuetext|placeholder|data-alt|data-text|data-more|data-chapter)=")([^"]*\p{L}[^"]*)"/$1 . tr_($2) . '"'/ge;
  $t =~ s/(^<button\b[^>]*\sdata-try=")([^"]+)"/$1 . tr_($2) . '"'/e;
  $t =~ s/(^<meta name="description" content=")([^"]*)"/$1 . tr_($2) . '"'/e;
  $t =~ s/(mailto:[^"?]*\?subject=)([^"&]*)(&amp;body=)([^"]*)/$1 . letter($2) . $3 . letter($4)/e;
  $t;
}
# Tags with something in them are numbered, so that nobody has to translate addresses.
sub short { my $kept = shift; join '', map {
  if (defined $_->{text}) { $_->{text} }
  elsif (defined $_->{raw}) { if ($_->{raw} eq '<br>') { '<br>' } else { push @$kept, [tag($_->{raw}), '']; '<' . @$kept . '/>' } }
  elsif ($_->{open} eq "<$_->{tag}>") { "$_->{open}" . short($kept, @{ $_->{in} }) . $_->{close} }
  else { push @$kept, [tag($_->{open}), $_->{close}]; my $n = @$kept; "<$n>" . short($kept, @{ $_->{in} }) . "</$n>" }
} @_ }
sub run {
  my @n = @_; my ($before, $after) = ('', '');
  my $empty = sub { my $n = shift; words($n) !~ /\S/ };
  if (words(@n) =~ /\p{L}/ && grep { defined $_->{text} && $_->{text} =~ /\S/ } @n) {
    $before .= one(shift @n) while $empty->($n[0]); $after = one(pop @n) . $after while $empty->($n[-1]);
    # Only one element was left, or several with nothing between them: each is a text of its own.
    if (grep { defined $_->{text} && $_->{text} =~ /\S/ } @n) {
      my @kept; my $text = short(\@kept, @n); my ($a, $middle, $b) = $text =~ /^(\s*)(.*?)(\s*)$/s;
      $middle = tr_($middle);
      $middle =~ s/<(\/?)(\d+)\/?>/$1 ? $kept[$2 - 1][1] : $kept[$2 - 1][0]/ge;
      return $before . $a . $middle . $b . $after;
    }
  }
  $before . join('', map { one($_) } @n) . $after;
}
sub one { my $n = shift; defined $n->{text} ? figures($n->{text}) : defined $n->{raw} ? ($n->{raw} =~ /^<(?:!|script)/ ? $n->{raw} : tag($n->{raw})) : tag($n->{open}) . many(@{ $n->{in} }) . $n->{close} }
sub many { my ($out, @run) = ('');
  for (@_) { if ($_->{block}) { $out .= run(@run) if @run; @run = (); $out .= one($_) } else { push @run, $_ } }
  $out . (@run ? run(@run) : '') }
sub page { my @tokens = $_[0] =~ /<!--.*?-->|<script\b.*?<\/script>|<svg\b.*?<\/svg>|<(?:"[^"]*"|[^>"])*>|[^<]+/gs; my ($all) = parse(\@tokens, ''); many(@$all) }

# --- What stands in every page, whatever its language ---

my $said = $job =~ /^http/ ? $job : ''; if (!$said) { ($said) = slurp('index.html') =~ /<link rel="canonical" href="(https:[^"]+)"/ or die "The pages have no address yet. Name it: perl tools/website/make.pl https://www.example.org/\n" }
my $at = $said =~ s{/*$}{/}r;
die "The address starts with https:// and has no page in it.\n" if $at !~ m{^https://[\w.-]+/(?:[\w-]+/)*$};
my @pages = ('', map { s{/index\.html$}{/}r } grep { my $dir = dirname($_); !grep { $_->{at} eq "$dir/" } @langs } sort glob '*/index.html');
my @scripts = sort glob 'js/*.js';
my $film_says = 'All the apps of Power Explorer for Windows in about a minute, with music.';
my %names;   # what each page is called in the menu
{ my ($foot) = slurp('index.html') =~ /<footer>(.*)<\/footer>/s; $names{$1} = $2 while $foot =~ /<li><a href="([\w-]+\/)">([^<]+)</g }
# The template: a page without what this script put into it.
sub bare { my $t = slurp($_[0]);
  $t =~ s/<link rel="(?:canonical|alternate)"[^>]*>\n//g; $t =~ s/<meta (?:property="og:(?:url|image|locale)[^"]*"|name="twitter:card")[^>]*>\n//g; $t =~ s/<script type="application\/ld\+json">.*?<\/script>\n//gs;
  $t =~ s/(<!--languages-->).*?(<!--\/languages-->)/$1$2/gs; $t }
my %bare = map { $_ => bare("${_}index.html") } @pages;
my @said = map { my $file = $_; my $t = slurp($file); [map { s/\\(.)/$1/gr } $t =~ /\bT\('((?:[^'\\]|\\.)*)'/g] } @scripts;

$harvest = 1; $l = $langs[0];
for my $page (@pages) { $place = $page ? $page =~ s{/}{}r : 'home'; page($bare{$page}) eq $bare{$page} or die "$place: this page is not read correctly\n"; tr_($film_says) unless $page; tr_('Languages') }
$place = 'scripts'; tr_($_) for map { @$_ } @said;
$harvest = 0;

# --- The tables ---

if ($job =~ /^--/) {
  ($l) = grep { $_->{code} eq ($more[0] // '') } @langs[1 .. $#langs]; $l or die "There is no table tools/website/texts/" . ($more[0] // '<code>') . ".txt. A new one needs only a line like \"name: Español\".\n";
  my $has = sub { my $t = shift; my @p = keys %{ $places{$t} }; !grep { !defined($l->{texts}{$_}{$t} // $l->{texts}{everywhere}{$t}) } @p };
  if ($job eq '--fill') {
    my %new; for (split /\r?\n/, slurp($more[1] =~ m{^(?:/|\w:)} ? $more[1] : "../$more[1]")) { next unless /\S/; /^(\d+)[ \t]+(.*\S)/ && $1 >= 1 && $1 <= @texts or die "Not a number and a text: $_\n"; my ($n, $t) = ($texts[$1 - 1], $2); $t eq '=' || same_tags($n, $t) or die "Other tags or places than in the English:\n  $n\n  $t\n"; $new{$n} = $t }
    my %parts; my @order = ('everywhere', (map { $_ ? s{/}{}r : 'home' } @pages), 'scripts');
    for my $t (@texts) {
      my @p = keys %{ $places{$t} }; my $home = @p > 1 ? 'everywhere' : $p[0];
      # A page may have a translation of its own for a text that is on others, too.
      my $all = $new{$t} // $l->{texts}{everywhere}{$t} // (@p == 1 ? $l->{texts}{$p[0]}{$t} : undef);
      for my $p (@p) { my $own = $l->{texts}{$p}{$t} // next; push @{ $parts{$p} }, [$t, $own] if @p > 1 && $own ne ($all // '') }
      push @{ $parts{$home} }, [$t, $all] if defined $all;
    }
    my $out = $l->{head}; $out =~ s/\n*$/\n/; for my $p (@order) { $out .= "\n[$p]\n" . join('', map { "$_->[0]\n\t$_->[1]\n" } @{ $parts{$p} }) if $parts{$p} }
    spit("../tools/website/texts/$l->{code}.txt", $out); print scalar(keys %new), " texts filled in\n";
  } elsif ($job eq '--lacks') { $has->($texts[$_]) or print $_ + 1, " $texts[$_]\n" for 0 .. $#texts }
  else { die "What is $job?\n" }
  exit;
}

# --- The pages ---

my $globe = '<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3c5 5.5 5 12.5 0 18M12 3c-5 5.5-5 12.5 0 18"/></svg>';
sub links { my ($page, $up, $lost) = @_; join '', map { my $to = $lost ? $_->{at} : $up . $_->{at} . $page; qq{<li><a href="} . ($to || './') . qq{" lang="} . ($_->{lang} // $_->{code}) . qq{" hreflang="} . ($_->{lang} // $_->{code}) . qq{"} . ($_ == $l ? ' aria-current="true"' : '') . ">$_->{name}</a></li>" } @langs }
sub menus { my ($t, $page, $up, $lost) = @_; my $links = links($page, $up, $lost); my $word = tr_('Languages');
  my @both = (qq{<button class="langs-open" popovertarget="langs-menu" aria-label="$word">$globe<span aria-hidden="true">} . uc($l->{code}) . qq{</span></button><div class="apps-menu langs-menu" id="langs-menu" popover><ul>$links</ul></div>},
    qq{<nav class="foot-langs" aria-label="$word"><ul>$links</ul></nav>});
  my $n = 0; $t =~ s/<!--languages--><!--\/languages-->/"<!--languages-->" . ($both[$n++] \/\/ die "$place: too many menus\n") . "<!--\/languages-->"/ge; $n == 2 or die "$place: it needs <!--languages--><!--/languages--> in the bar and in the footer\n"; $t }

my %ready;
for (@langs) {
  $l = $_; my $home = $at . $l->{at}; my $code = $l->{lang} // 'en';
  for my $page (@pages) {
    $place = $page ? $page =~ s{/}{}r : 'home'; my $deep = () = "$l->{at}$page" =~ /\//g; my $up = '../' x $deep;
    my $t = $l->{at} ? page($bare{$page}) : $bare{$page};
    my ($title) = $t =~ /<title>(.*?)<\/title>/ or die "$place has no title\n"; my ($about) = $t =~ /<meta name="description" content="([^"]*)"/ or die "$place has no description\n";
    my $url = $home . $page; my $picture = "img/preview-$place.jpg"; -f $picture or warn "missing: $picture\n"; my $shown = $at . $picture;

    my @graph;
    if (!$page) {
      push @graph, { '@type' => 'WebSite', name => 'Power Explorer', inLanguage => $code, '@id' => "$home#website", url => $home };
      push @graph, { '@type' => 'SoftwareApplication', name => 'Power Explorer', license => 'https://www.gnu.org/licenses/gpl-3.0.html', operatingSystem => 'Windows 10, Windows 11', applicationCategory => 'UtilitiesApplication', author => { '@type' => 'Person', name => 'Mohammad Hosein Abedini' },
        description => plain($about), featureList => [map { tr_($names{$_}) } grep { $names{$_} && !/^(?:privacy|install|contact)\// } @pages], '@id' => "$home#app", url => $home, image => $shown, downloadUrl => 'https://github.com/mhabedini/power-explorer/releases/latest/download/PowerExplorerSetup.exe' };
      # The film has a section on the home page. Search engines want its picture and file by full address.
      push @graph, { '@type' => 'VideoObject', '@id' => "$home#film", name => plain($title), description => tr_($film_says), duration => 'PT1M6S', uploadDate => '2026-12-30', thumbnailUrl => "${at}img/film.webp", contentUrl => "${at}film/power-explorer.mp4" };
    } else {
      push @graph, { '@type' => ($page eq 'contact/' ? 'ContactPage' : 'WebPage'), name => plain($title), description => plain($about), inLanguage => $code, '@id' => $url, url => $url, primaryImageOfPage => { '@type' => 'ImageObject', url => $shown }, isPartOf => { '@id' => "$home#website" }, about => { '@id' => "$home#app" } };
      push @graph, { '@type' => 'BreadcrumbList', itemListElement => [ { '@type' => 'ListItem', position => 1, name => 'Power Explorer', item => $home }, { '@type' => 'ListItem', position => 2, name => tr_($names{$page} // die("$page is not in the footer\n")), item => $url } ] };
    }
    my $data = $json->encode({ '@context' => 'https://schema.org', '@graph' => \@graph }); $data =~ s/<\//<\\\//g;

    if ($l->{at}) {
      # Pages lead to pages of the same language, and pictures, styles and scripts lie one folder higher.
      $t =~ s{((?:src|href|poster|srcset)=")([^"]*)}{my ($name, $url) = ($1, $2); $name . ($url =~ s,(^|\,\s*)((?:\.\./)?(?:css|js|icons|img|film)/),$1../$2,gr)}ge;
      $t =~ s/<html lang="en" dir="ltr">/<html lang="$code" dir="$l->{dir}">/ or die "$place: <html>\n";
      $t =~ s{(<script src="[^"]*js/site\.js")}{<script src="${\($page ? '../' : '')}texts.js" defer></script>\n$1} or die "$place: site.js\n";
    }
    $t =~ s/(<meta property="og:title" content=")[^"]*/$1$title/ or die "$place: og:title\n"; $t =~ s/(<meta property="og:description" content=")[^"]*/$1$about/ or die "$place: og:description\n";
    my $versions = join '', map { sprintf qq{<link rel="alternate" hreflang="%s" href="%s">\n}, @$_ } (map { [$_->{lang} // 'en', "$at$_->{at}$page"] } @langs), ['x-default', "$at$page"];
    $t =~ s{(<meta name="robots"[^>]*>\n)}{$1<link rel="canonical" href="$url">\n$versions} or die "$place: robots\n";
    my $locale = $l->{locale} ? qq{<meta property="og:locale" content="$l->{locale}">\n} : '';
    $t =~ s{(<meta property="og:description"[^>]*>\n)}{$1$locale<meta property="og:url" content="$url">\n<meta property="og:image" content="$shown">\n<meta property="og:image:width" content="1200">\n<meta property="og:image:height" content="630">\n<meta name="twitter:card" content="summary_large_image">\n} or die "$place: og\n";
    $t =~ s{</head>}{<script type="application/ld+json">\n$data</script>\n</head>} or die "$place: head\n";
    $ready{"$l->{at}${page}index.html"} = menus($t, $page, $up);
  }
  next unless $l->{at};
  $place = 'scripts'; my %texts; for my $text (map { @$_ } @said) { my $t = tr_($text); $texts{$text} = $t if $t ne $text }
  $ready{"$l->{at}texts.js"} = "// Made by tools/website/make.pl from tools/website/texts/$l->{code}.txt.\nconst TEXTS = " . $json->encode({ home => $l->{at}, digits => $l->{digits}, marks => $l->{marks}, texts => \%texts }) =~ s/\n$//r . ";\n";
  for my $part (sort keys %{ $l->{texts} }) { $used{$l->{code}}{$part}{$_} or print "$l->{code}: no longer on a page: [$part] $_\n" for sort keys %{ $l->{texts}{$part} } }
}
# Half a page in English is worse than none.
if (%lacks) { print "$_ lacks " . keys(%{ $lacks{$_} }) . " texts, see: perl tools/website/make.pl --lacks $_\n" for sort keys %lacks; die "Nothing was written.\n" }
spit($_, $ready{$_}) for sort keys %ready;

my $map = '';
for my $version (@langs) { for my $page (@pages) {
  my @d = localtime((stat "$version->{at}${page}index.html")[9]);
  $map .= sprintf "  <url><loc>%s</loc><lastmod>%04d-%02d-%02d</lastmod>%s</url>\n", "$at$version->{at}$page", $d[5] + 1900, $d[4] + 1, $d[3],
    join '', map { sprintf '<xhtml:link rel="alternate" hreflang="%s" href="%s"/>', @$_ } (map { [$_->{lang} // 'en', "$at$_->{at}$page"] } @langs), ['x-default', "$at$page"];
} }
spit('sitemap.xml', qq{<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" xmlns:xhtml="http://www.w3.org/1999/xhtml">\n$map</urlset>\n});
spit('robots.txt', "User-agent: *\nAllow: /\n\nSitemap: ${at}sitemap.xml\n");
# A wrong address can be asked for in any language, and GitHub shows one page for all of them. Its menu leads to the home pages.
{ $l = $langs[0]; $place = '404'; my $base = $at =~ s{^https://[^/]+}{}r; my $t = bare('404.html'); $t =~ s/<base href="[^"]*">/<base href="$base">/ or die "404: base\n"; spit('404.html', menus($t, '', '', 1)) }
our $written //= 0;
print scalar(@pages), " pages in ", scalar(@langs), " languages for $at, $written files written\n";
