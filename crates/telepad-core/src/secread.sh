#!/bin/sh
# Telepad security read (#235-#240). Read-only: it prints facts and changes nothing.
#
# Installed as /usr/local/libexec/telepad-secread (#236) it runs as root through
# one sudoers line that allows it with no arguments. Without it Telepad runs this
# same text as the login user, which reads what that user may read and says
# "noaccess" for the rest. Arguments are ignored.
#
# The first line on stdin picks what to read:
#   live       processes, outbound connections, mail queue (every round)
#   slow       startup entries, SSH keys of every account, hardening, audit
#              results, detected applications (every 6 hours)
#   integrity  package file checksums of programs and libraries (daily)
#   appscan    web roots, public folders, application rules (daily)
#   hunt       indicators of compromise (on request)
#   logs       security events from logs (on request)
#   certs      TLS certificates served on local ports and kept in files
#              (#233, #234; with the slow tier)
# Lines after it are data for appscan / hunt / logs: they are compared with
# grep -F or test, never run and never evaluated.
# Never printed: /etc/shadow, private keys, environments of processes, file
# contents other than the lines described per section.
export LC_ALL=C
PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
umask 077
TPV=2
MODE=live
IFS= read -r MODE || true
case "$MODE" in live | slow | integrity | appscan | hunt | logs | certs) ;; *) MODE=live ;; esac
HAS_TO=""
command -v timeout >/dev/null 2>&1 && HAS_TO=1
to() {
  s=$1
  shift
  if [ -n "$HAS_TO" ]; then timeout "$s" "$@"; else "$@"; fi
}
ME=$(id -u 2>/dev/null)
SHA=""
if command -v sha256sum >/dev/null 2>&1; then SHA=sha256sum; fi
fsha() { # sha256 of a file, or crc: with cksum
  if [ -n "$SHA" ]; then $SHA "$1" 2>/dev/null | awk '{print $1}'
  else cksum "$1" 2>/dev/null | awk '{print "crc:" $1}'; fi
}
ssha() { # sha256 of stdin
  if [ -n "$SHA" ]; then $SHA 2>/dev/null | awk '{print $1}'
  else cksum 2>/dev/null | awk '{print "crc:" $1}'; fi
}
na() { echo "N|$1"; }
fmeta() { # path -> uid|mode|mtime
  ls -lnd "$1" 2>/dev/null | awk '{print $3 "|" $1}' | head -n 1 | tr -d '\n'
  printf '|%s' "$(date -r "$1" +%s 2>/dev/null)"
}
pre() { # prefix every line with $1 (awk: no sed delimiter in paths)
  awk -v p="$1" '{ print p $0 }'
}
clean() { # one line, printable, at most 300 characters
  tr -d '\000-\010\013-\037\177' | cut -c1-300
}

echo "===SECMETA==="
echo "version=$TPV"
echo "mode=$MODE"
echo "uid=$ME"
echo "user=$(id -un 2>/dev/null)"
echo "now=$(date +%s 2>/dev/null)"
case "$0" in
  /*)
    echo "via=helper"
    echo "sha=$(fsha "$0")"
    echo "self=$(ls -lnd "$0" 2>/dev/null | awk '{print $1 "|" $3 "|" $4}')"
    f=/etc/sudoers.d/telepad-secread
    echo "sudoers=$(ls -lnd "$f" 2>/dev/null | awk '{print $1 "|" $3 "|" $4}')"
    grep -v '^[[:space:]]*#' "$f" 2>/dev/null | grep . | head -n 5 | sed 's/^/sudoersline=/'
    ;;
  *) echo "via=inline" ;;
esac

# Accounts: name:uid:home:shell. Login shells are what dotfiles and keys matter for.
accounts() {
  awk -F: '{print $1 ":" $3 ":" $6 ":" $7}' /etc/passwd 2>/dev/null | head -n 2000
}
login_shell() {
  case "$1" in */nologin | */false | */sync | */shutdown | */halt | "") return 1 ;; esac
  return 0
}

# ------------------------------------------------------------------ live
sec_live() {
  echo "===SECPROC==="
  [ "$ME" = 0 ] || na "processes of other users (their programs cannot be seen)"
  {
    ls -l /proc/[0-9]*/exe 2>/dev/null | awk '{
      i = index($0, " -> "); if (!i) next
      j = index($0, "/proc/"); s = substr($0, j + 6); k = index(s, "/")
      print "E " substr(s, 1, k - 1) " " substr($0, i + 4) }'
    echo "--ps"
    if ! ps -eo pid=,user=,pcpu=,args= 2>/dev/null; then
      echo "--nocpu"
      ps -o pid=,user=,args= 2>/dev/null || for d in /proc/[0-9]*; do
        a=$(tr '\000' ' ' <"$d/cmdline" 2>/dev/null | cut -c1-200)
        [ -n "$a" ] && echo "${d#/proc/} ? $a"
      done
    fi
  } | awk '
    function base(p,  n, a) { n = split(p, a, "/"); return a[n] }
    /^E / { exe[$2] = substr($0, length($1) + length($2) + 3); next }
    $0 == "--ps" { ps = 1; next }
    $0 == "--nocpu" { nocpu = 1; next }
    ps {
      pid = $1; user = $2
      if (nocpu) { cpu = ""; args = $0; sub(/^[ ]*[^ ]+[ ]+[^ ]+[ ]*/, "", args) }
      else { cpu = $3; args = $0; sub(/^[ ]*[^ ]+[ ]+[^ ]+[ ]+[^ ]+[ ]*/, "", args) }
      e = exe[pid]; a0 = args; sub(/ .*/, "", a0)
      why = ""
      if (e ~ / \(deleted\)$/ || e ~ /^\/?memfd:/) why = "deleted"
      else if (e ~ /^\/(tmp|var\/tmp|dev\/shm)\//) why = "temp"
      else if (e ~ /\/\./) why = "hidden"
      else if (e != "" && args ~ /^\[.*\]$/) why = "kthread-title"
      else if (e != "" && a0 ~ /^(kthreadd|kworker|ksoftirqd|kswapd|migration|rcu_|watchdog|khugepaged|kcompactd|kauditd|kblockd|jbd2)/) why = "kthread-name"
      else if (e != "" && base(e) ~ /^(perl|python[0-9.]*|ruby|php[0-9.]*|node|sh|bash|dash|ash|zsh|ksh|busybox|lua[0-9.]*)$/ && a0 ~ /^\// && base(a0) != base(e) && a0 !~ /\.(pl|py|rb|php|js|sh|lua)$/) why = "title"
      else if (cpu != "" && cpu + 0 >= 50) why = "cpu"
      if (why != "" && shown < 200) {
        shown++
        print "P|" pid "|" user "|" cpu "|" why "|" e "|" substr(args, 1, 200)
      }
    }'

  echo "===SECCONN==="
  if command -v ss >/dev/null 2>&1; then
    [ "$ME" = 0 ] || na "programs owning other users' connections"
    lp=$(ss -tln 2>/dev/null | awk 'NR > 1 { n = split($4, a, ":"); print a[n] }' | sort -u | tr '\n' ' ')
    ss -tnp state established 2>/dev/null | awk -v lp=" $lp " '
      $1 == "Recv-Q" { next }
      NF >= 4 {
        n = split($3, a, ":"); port = a[n]
        dir = (index(lp, " " port " ") ? "in" : "out")
        p = ""; for (i = 5; i <= NF; i++) p = p $i
        if (shown < 500) { shown++; print "C|" dir "|" $3 "|" $4 "|" p }
      }'
  fi

  echo "===MAILQ==="
  Q=""
  for q in /usr/sbin/postqueue /usr/bin/postqueue /opt/*/common/sbin/postqueue /opt/*/postfix/sbin/postqueue; do
    [ -x "$q" ] && { Q=$q; break; }
  done
  if [ -n "$Q" ]; then
    echo "tool=postfix"
    to 20 "$Q" -p 2>/dev/null | awk '
      /^[0-9A-Za-z][0-9A-Za-z][0-9A-Za-z][0-9A-Za-z][0-9A-Za-z]+[*!]? +[0-9]+ / { n++; s[$NF]++ }
      END { print "count=" (n + 0); for (k in s) if (shown++ < 200) print "sender=" s[k] "|" k }'
  elif command -v exim >/dev/null 2>&1 || command -v exim4 >/dev/null 2>&1; then
    X=exim
    command -v exim >/dev/null 2>&1 || X=exim4
    echo "tool=exim"
    to 20 "$X" -bp 2>/dev/null | awk '
      /^ *[0-9]+[mhd] / { n++; s[$NF]++ }
      END { print "count=" (n + 0); for (k in s) if (shown++ < 200) print "sender=" s[k] "|" k }'
  fi
}

# ------------------------------------------------------------------ slow
# One line per file (F) and per meaningful line (L) of the places a program can
# start itself from; N = could not read.
fileitem() { # kind path
  [ -e "$2" ] || return 0
  if [ -r "$2" ] || [ -L "$2" ]; then
    if [ -L "$2" ]; then echo "F|$1|$2|$(fmeta "$2")|link:$(readlink "$2" 2>/dev/null | clean)"
    elif [ -f "$2" ]; then echo "F|$1|$2|$(fmeta "$2")|$(fsha "$2")"
    fi
  else
    na "$2"
  fi
}
lines() { # kind path [filter]
  [ -f "$2" ] || return 0
  [ -r "$2" ] || return 0
  grep -v '^[[:space:]]*#' "$2" 2>/dev/null | grep -v '^[[:space:]]*$' | {
    if [ -n "$3" ]; then grep -E "$3"; else cat; fi
  } | head -n 200 | clean | pre "L|$1|$2|"
}
startdir() { # kind dir [lines-filter|-]
  [ -d "$2" ] || return 0
  if [ ! -r "$2" ] || [ ! -x "$2" ]; then na "$2"; return 0; fi
  for f in "$2"/* "$2"/.[!.]*; do
    [ -e "$f" ] || [ -L "$f" ] || continue
    [ -d "$f" ] && [ ! -L "$f" ] && continue
    fileitem "$1" "$f"
    [ "$3" = "-" ] || lines "$1" "$f" "$3"
  done
}

sec_startup() {
  echo "===SECSTARTUP==="
  for d in /var/spool/cron /var/spool/cron/crontabs; do
    [ -d "$d" ] || continue
    if [ -r "$d" ] && [ -x "$d" ]; then
      for f in "$d"/*; do [ -f "$f" ] && { fileitem cron "$f"; lines cron "$f"; }; done
    else
      na "$d (crontabs of every user)"
    fi
  done
  for f in /etc/crontab /etc/anacrontab; do fileitem cron "$f"; lines cron "$f"; done
  startdir cron /etc/cron.d
  for d in hourly daily weekly monthly; do startdir cronscript "/etc/cron.$d" -; done
  for d in /var/spool/at /var/spool/cron/atjobs; do startdir at "$d" -; done
  for d in /etc/systemd/system /etc/systemd/system/*.wants /etc/systemd/user; do
    startdir systemd "$d" '^(Exec[A-Za-z]*|OnCalendar|ListenStream)='
  done
  for f in /etc/rc.local /etc/rc.d/rc.local; do fileitem rclocal "$f"; lines rclocal "$f"; done
  startdir initd /etc/init.d -
  startdir xinetd /etc/xinetd.d '(server|server_args|disable)'
  startdir profiled /etc/profile.d
  fileitem preload /etc/ld.so.preload
  lines preload /etc/ld.so.preload
  startdir autostart /etc/xdg/autostart '^Exec='
  accounts | while IFS=: read -r u uid h sh; do
    [ -n "$h" ] && [ -d "$h" ] && [ "$h" != / ] || continue
    if [ "$uid" != 0 ] && ! login_shell "$sh"; then continue; fi
    if [ ! -r "$h" ] || [ ! -x "$h" ]; then na "$h (home of $u)"; continue; fi
    for f in .bashrc .bash_profile .bash_login .profile .zshrc .zprofile .cshrc; do
      [ -f "$h/$f" ] && { fileitem dotfile "$h/$f"; lines dotfile "$h/$f"; }
    done
    startdir usersystemd "$h/.config/systemd/user" '^(Exec[A-Za-z]*|OnCalendar)='
    startdir autostart "$h/.config/autostart" '^Exec='
  done
}

sec_keys() {
  echo "===SECKEYS==="
  akf=$(grep -i '^[[:space:]]*AuthorizedKeysFile' /etc/ssh/sshd_config 2>/dev/null | head -n 1 | awk '{$1 = ""; print}')
  [ -n "$akf" ] || akf=".ssh/authorized_keys .ssh/authorized_keys2"
  accounts | while IFS=: read -r u uid h sh; do
    [ -n "$h" ] || continue
    for p in $akf; do
      case "$p" in none) continue ;; esac
      f=$(printf '%s' "$p" | sed -e "s#%h#$h#g" -e "s#%u#$u#g" -e 's#%%#%#g')
      case "$f" in /*) ;; *) f="$h/$f" ;; esac
      [ -e "$f" ] || continue
      if [ -r "$f" ]; then
        grep -v '^[[:space:]]*#' "$f" 2>/dev/null | grep . | head -n 100 | clean |
          pre "K|$u|$sh|$f|"
      else
        na "$f (keys of $u)"
      fi
    done
  done
}

normfw() {
  grep -v '^#' | sed -e 's/\[[0-9]*:[0-9]*\]//g' |
    grep -v -E 'DOCKER|docker|KUBE|cali-|CNI|cni|f2b-|fail2ban|LIBVIRT|ts-input|ts-forward|^COMMIT$' | sort | ssha
}

sec_hard() {
  echo "===SECHARD==="
  for m in /tmp /var/tmp /dev/shm; do
    o=$(awk -v m="$m" '$2 == m { o = $4 } END { print o }' /proc/mounts 2>/dev/null)
    echo "M|$m|${o:--}"
  done
  if [ -r /etc/sudoers ]; then
    for f in /etc/sudoers /etc/sudoers.d/*; do
      [ -f "$f" ] || continue
      awk '/\\$/ { sub(/\\$/, ""); l = l $0; next } { print l $0; l = "" }' "$f" 2>/dev/null |
        grep -v '^[[:space:]]*#' | grep -E 'NOPASSWD|^[[:space:]]*Cmnd_Alias' | head -n 200 | clean |
        pre "S|$f|"
    done
  elif [ -e /etc/sudoers ]; then
    na "/etc/sudoers"
  fi
  # Programs root starts from cron and systemd: writable by anyone?
  {
    awk '!/^[[:space:]]*#/ && NF >= 7 && $6 == "root"' /etc/crontab /etc/cron.d/* 2>/dev/null
    cat /var/spool/cron/root /var/spool/cron/crontabs/root 2>/dev/null | grep -v '^[[:space:]]*#'
    grep -h -E '^Exec[A-Za-z]*=' /etc/systemd/system/*.service /etc/systemd/system/*/*.service 2>/dev/null
  } | tr ' =;"' '\n\n\n\n' | grep '^/[A-Za-z0-9._/-]*$' | sort -u | head -n 300 | while read -r p; do
    [ -e "$p" ] || continue
    if [ -n "$(find -L "$p" -maxdepth 0 -perm -0002 2>/dev/null)" ]; then
      echo "W|$p|writable by anyone"
      continue
    fi
    d=${p%/*}
    while [ -n "$d" ]; do
      if [ -n "$(find -L "$d" -maxdepth 0 -perm -0002 ! -perm -1000 2>/dev/null)" ]; then
        echo "W|$p|folder $d writable by anyone"
        break
      fi
      d=${d%/*}
    done
  done
  if command -v iptables-save >/dev/null 2>&1; then
    for v in 4 6; do
      if [ $v = 4 ]; then s=iptables-save; files="/etc/sysconfig/iptables /etc/iptables/rules.v4"
      else s=ip6tables-save; files="/etc/sysconfig/ip6tables /etc/iptables/rules.v6"; fi
      command -v $s >/dev/null 2>&1 || continue
      if [ "$ME" != 0 ]; then na "firewall rules ($s)"; continue; fi
      rt=$(to 20 $s 2>/dev/null | normfw)
      for f in $files; do
        [ -r "$f" ] && echo "FW|ipv$v|$rt|$(normfw <"$f")|$f"
      done
    done
  fi
  if command -v firewall-cmd >/dev/null 2>&1 && to 10 firewall-cmd --state >/dev/null 2>&1; then
    rt=$(to 20 firewall-cmd --list-all-zones 2>/dev/null | ssha)
    pm=$(to 20 firewall-cmd --permanent --list-all-zones 2>/dev/null | ssha)
    echo "FW|firewalld|$rt|$pm|permanent"
  fi
}

sec_audit() {
  echo "===AUDIT==="
  for f in /var/lib/telepad/audit/*.result; do
    [ -e "$f" ] || continue
    if [ -r "$f" ]; then
      echo "file=$f"
      echo "mtime=$(date -r "$f" +%s 2>/dev/null)"
      head -n 80 "$f" 2>/dev/null | clean | sed 's/^/| /'
      echo "end"
    else
      na "$f"
    fi
  done
  L=/var/log/lynis-report.dat
  if [ -e "$L" ]; then
    if [ -r "$L" ]; then
      echo "lynis=$L"
      echo "mtime=$(date -r "$L" +%s 2>/dev/null)"
      grep -E '^(hardening_index|warning\[\]|suggestion\[\]|report_datetime_end|lynis_version)=' "$L" 2>/dev/null |
        head -n 400 | clean | sed 's/^/| /'
      echo "end"
    else
      na "$L"
    fi
  fi
}

# Applications the profiles of #240 know, found by install markers and processes.
sec_apps() {
  echo "===SECAPPS==="
  v() { "$@" 2>&1 | head -n 1 | clean; }
  command -v postconf >/dev/null 2>&1 && echo "A|postfix|$(postconf -h mail_version 2>/dev/null | clean)|"
  for s in /opt/*/common/sbin/postfix; do
    [ -x "$s" ] || continue
    r=${s%/common/sbin/postfix}
    echo "A|mailsuite|$(cat "$r/.version" "$r/VERSION" 2>/dev/null | head -n 1 | clean)|$r"
  done
  command -v dovecot >/dev/null 2>&1 && echo "A|dovecot|$(v dovecot --version)|"
  { command -v exim >/dev/null 2>&1 || command -v exim4 >/dev/null 2>&1; } && echo "A|exim||"
  command -v nginx >/dev/null 2>&1 && echo "A|nginx|$(v nginx -v | sed 's|.*nginx/||')|"
  for a in apache2 httpd; do command -v $a >/dev/null 2>&1 && echo "A|apache|$(v $a -v | sed 's|.*Apache/||;s| .*||')|"; done
  command -v caddy >/dev/null 2>&1 && echo "A|caddy|$(v caddy version)|"
  command -v haproxy >/dev/null 2>&1 && echo "A|haproxy|$(v haproxy -v | awk '{print $3}')|"
  command -v traefik >/dev/null 2>&1 && echo "A|traefik||"
  for p in php php8 php7; do
    command -v $p >/dev/null 2>&1 && { echo "A|php|$($p -r 'echo PHP_VERSION;' 2>/dev/null | clean)|"; break; }
  done
  ls -d /etc/php/*/fpm /etc/php-fpm.d 2>/dev/null | head -n 5 | sed 's/^/A|php-fpm||/'
  command -v node >/dev/null 2>&1 && echo "A|node|$(v node --version | sed 's/^v//')|"
  for d in /opt/tomcat* /usr/share/tomcat* /var/lib/tomcat* /opt/*/jetty_base /opt/jetty* /opt/wildfly*; do
    [ -d "$d" ] && echo "A|java-web||$d"
  done
  if command -v docker >/dev/null 2>&1; then
    { docker ps --format '{{.Image}}|{{.Names}}' 2>/dev/null || sudo -n docker ps --format '{{.Image}}|{{.Names}}' 2>/dev/null; } |
      grep -i -E 'nginx-proxy-manager|traefik|caddy|haproxy|nginx|httpd|php|tomcat|wordpress' | head -n 50 | clean |
      sed 's/^/A|container||/'
  fi
  for f in /etc/supervisord.conf /etc/supervisor/supervisord.conf; do
    [ -e "$f" ] && echo "A|supervisor||$f"
  done
}

# ------------------------------------------------------------------ integrity
sec_integrity() {
  echo "===SECINTEGRITY==="
  if [ "$ME" != 0 ]; then na "package file checksums need root"; return; fi
  if command -v rpm >/dev/null 2>&1; then
    echo "tool=rpm"
    to 300 rpm -Va --nomtime 2>/dev/null | grep -E '^..5' |
      grep -E ' /(usr/)?s?bin/| /(usr/)?lib(64)?/' | head -n 200 | clean | sed 's/^/X|/'
    echo "done=1"
  elif command -v debsums >/dev/null 2>&1; then
    echo "tool=debsums"
    to 300 debsums -s 2>&1 | grep -E '/(usr/)?s?bin/|/(usr/)?lib(64)?/' | head -n 200 | clean | sed 's/^/X|/'
    echo "done=0"
  elif command -v dpkg >/dev/null 2>&1; then
    echo "tool=dpkg"
    to 300 dpkg --verify 2>/dev/null | grep -E '^..5' |
      grep -E ' /(usr/)?s?bin/| /(usr/)?lib(64)?/' | head -n 200 | clean | sed 's/^/X|/'
    echo "done=0"
  else
    echo "tool="
  fi
}

# ------------------------------------------------------------------ appscan
# Data lines: advisory rules of #240, fields split by the unit separator (0x1f,
# regular expressions may hold "|"): R, id, file glob, unsafe, safe, regex (1/0).
sec_appscan() {
  echo "===SECWEB==="
  roots=""
  for d in /var/www /srv/www /srv/http /usr/share/nginx/html /var/lib/tomcat*/webapps \
    /opt/tomcat*/webapps /opt/*/jetty_base/webapps /opt/*/jetty/webapps /opt/jetty*/webapps; do
    [ -d "$d" ] && roots="$roots $d"
  done
  if command -v nginx >/dev/null 2>&1; then
    for r in $(to 10 nginx -T 2>/dev/null | awk '$1 == "root" { gsub(/;/, "", $2); print $2 }' | sort -u | head -n 20); do
      [ -d "$r" ] && roots="$roots $r"
    done
  fi
  for r in $roots; do echo "root=$r"; done
  for r in $roots; do
    if [ ! -r "$r" ]; then na "$r"; continue; fi
    to 60 find "$r" -xdev -maxdepth 12 -type f \( -name '*.php' -o -name '*.phtml' -o -name '*.jsp' \
      -o -name '*.jspx' -o -name '*.asp' -o -name '*.aspx' -o -name '*.cgi' \) -size -2048k 2>/dev/null |
      head -n 20000 | while read -r f; do
      m=$(grep -l -E 'Runtime\.getRuntime\(\)\.exec|ProcessBuilder|defineClass|eval\(base64_decode|assert\(\$_|system\(\$_|passthru\(|shell_exec\(|preg_replace\(.*/e' "$f" 2>/dev/null)
      [ -n "$m" ] && echo "S|$f|$(fmeta "$f")|$(fsha "$f")|$(grep -o -E 'Runtime\.getRuntime\(\)\.exec|ProcessBuilder|defineClass|eval\(base64_decode|assert\(\$_|system\(\$_|passthru\(|shell_exec\(|preg_replace\(.*/e' "$f" 2>/dev/null | head -n 1 | clean)"
      echo "J|$f|$(fmeta "$f")"
    done | head -n 5000
    to 30 find "$r" -xdev -maxdepth 6 -type f \( -name '.env' -o -name '*.sql' -o -name '*.bak' -o -name '*.old' \
      -o -name '*.zip' -o -name '*.tar' -o -name '*.tar.gz' -o -name '*.tgz' -o -name '*.7z' -o -name 'phpinfo.php' \
      -o -name '*dump*' -o -name '*.swp' \) 2>/dev/null | head -n 200 | while read -r f; do
      echo "D|$f|$(fmeta "$f")"
    done
  done
  echo "===SECRULES==="
  US=$(printf '\037')
  while IFS=$US read -r kind id glob unsafe safe re; do
    [ "$kind" = R ] || continue
    case "$glob" in /*) ;; *) continue ;; esac
    g=-F
    [ "$re" = 1 ] && g=-E
    for f in $glob; do
      [ -f "$f" ] || continue
      if [ ! -r "$f" ]; then echo "R|$id|$f|noaccess"; continue; fi
      u=0; s=0
      [ -n "$unsafe" ] && grep -q $g -e "$unsafe" "$f" 2>/dev/null && u=1
      [ -n "$safe" ] && grep -q $g -e "$safe" "$f" 2>/dev/null && s=1
      echo "R|$id|$f|$u|$s"
    done
  done
  echo "===SECPID==="
  for f in /run/*.pid /var/run/*/*.pid /run/*/*.pid /opt/*/log/*.pid /opt/*/run/*.pid /opt/*/data/*/*.pid; do
    [ -f "$f" ] && [ -r "$f" ] || continue
    p=$(head -c 20 "$f" 2>/dev/null | tr -dc '0-9')
    [ -n "$p" ] || continue
    if [ -d "/proc/$p" ]; then a=1; else a=0; fi
    echo "I|$f|$p|$a"
  done 2>/dev/null | head -n 300
  echo "===SECCRONBLOCK==="
  for f in /var/spool/cron/* /var/spool/cron/crontabs/*; do
    [ -f "$f" ] && [ -r "$f" ] || continue
    awk -v f="$f" '
      /^# *[A-Z0-9_]*START *$/ { inb = 1; seen = 1; next }
      /^# *[A-Z0-9_]*END *$/ { inb = 0; next }
      seen && !inb && !/^[[:space:]]*#/ && NF { print "B|" f "|" $0 }' "$f" 2>/dev/null | head -n 50 | clean
  done
}

# ------------------------------------------------------------------ hunt
# Data lines: <kind>|<value>, kinds ip, domain, path, name, sha256, proc, text.
sec_hunt() {
  echo "===HUNT==="
  ips=""; doms=""; procs=""
  tmp_conn=$(ss -tnp 2>/dev/null | head -n 5000)
  tmp_ps=$(ps -eo pid=,user=,args= 2>/dev/null | head -n 5000)
  while IFS='|' read -r kind val; do
    [ -n "$val" ] || continue
    case "$kind" in
      ip)
        printf '%s\n' "$tmp_conn" | grep -F -e "$val" | head -n 20 | clean | pre "H|ip|$val|connection|"
        for f in /var/log/secure /var/log/auth.log /var/log/maillog /var/log/mail.log /var/log/messages /var/log/syslog; do
          [ -r "$f" ] && grep -F -e "$val" "$f" 2>/dev/null | tail -n 5 | clean | pre "H|ip|$val|$f|"
        done
        ;;
      domain)
        for f in /etc/hosts /etc/resolv.conf /var/log/messages /var/log/syslog; do
          [ -r "$f" ] && grep -F -i -e "$val" "$f" 2>/dev/null | tail -n 5 | clean | pre "H|domain|$val|$f|"
        done
        ;;
      path)
        case "$val" in /*) ;; *) continue ;; esac
        [ -e "$val" ] && echo "H|path|$val|$val|$(fmeta "$val")"
        ;;
      name)
        for r in /tmp /var/tmp /dev/shm /etc /root /home /opt /usr/local /var/www; do
          [ -d "$r" ] || continue
          to 30 find "$r" -xdev -maxdepth 8 -name "$val" 2>/dev/null | head -n 20 | clean |
            pre "H|name|$val|found|"
        done
        ;;
      sha256)
        for r in /tmp /var/tmp /dev/shm /usr/local/bin /usr/local/sbin /root /etc/cron.d; do
          [ -d "$r" ] || continue
          to 60 find "$r" -xdev -maxdepth 4 -type f -size -20480k 2>/dev/null | head -n 2000 | while read -r f; do
            [ "$(fsha "$f")" = "$val" ] && echo "H|sha256|$val|found|$f"
          done
        done
        ;;
      proc)
        printf '%s\n' "$tmp_ps" | grep -F -e "$val" | grep -v 'telepad-secread' | head -n 20 | clean |
          pre "H|proc|$val|process|"
        ;;
      text)
        for f in /etc/crontab /etc/cron.d/* /var/spool/cron/* /var/spool/cron/crontabs/* /etc/rc.local \
          /etc/rc.d/rc.local /etc/systemd/system/*.service /etc/profile.d/* /var/log/secure /var/log/auth.log \
          /var/log/maillog /var/log/mail.log /var/log/messages /var/log/syslog; do
          [ -f "$f" ] && [ -r "$f" ] || continue
          grep -F -e "$val" "$f" 2>/dev/null | tail -n 5 | clean | pre "H|text|$val|$f|"
        done
        ;;
    esac
  done
  [ "$ME" = 0 ] || na "files, logs and processes of other users"
}

# ------------------------------------------------------------------ logs
# Data line: days|<n> (1, 7 or 30). Prints matching lines only, capped per source.
sec_logs() {
  days=7
  while IFS='|' read -r k v; do
    [ "$k" = days ] && case "$v" in 1 | 7 | 30) days=$v ;; esac
  done
  echo "===SECLOG==="
  echo "days=$days"
  echo "year=$(date +%Y)"
  since=$(date -d "-$days days" '+%Y-%m-%d' 2>/dev/null)
  pat='Failed password|Accepted (password|publickey|keyboard-interactive)|Invalid user|authentication failure|SASL [A-Z0-9-]* authentication failed|sasl_username=|auth failed|Authentication failed|authentication failed|imap-login|pop3-login|reject: RCPT|Login failed|login failed'
  if [ ! -e /var/log/secure ] && [ ! -e /var/log/auth.log ] && command -v journalctl >/dev/null 2>&1 && [ -n "$since" ]; then
    to 60 journalctl --since "$since" -o short-iso --no-pager 2>/dev/null | grep -E "$pat" | tail -n 20000 | clean |
      sed 's/^/J|/'
  fi
  for f in /var/log/secure /var/log/maillog /var/log/*.log /opt/*/log/audit.log; do
    [ -f "$f" ] || continue
    if [ ! -r "$f" ]; then na "$f"; continue; fi
    to 60 grep -E "$pat" "$f" 2>/dev/null | tail -n 20000 | clean | pre "F|$f|"
  done
  for f in /var/log/nginx/access.log /var/log/apache2/access.log /var/log/httpd/access_log \
    /var/log/tomcat*/localhost_access_log*.txt /opt/*/log/access_log* /opt/*/logs/*access*; do
    [ -f "$f" ] || continue
    if [ ! -r "$f" ]; then na "$f"; continue; fi
    to 60 grep -E '\.(php|phtml|jspx?|aspx?|cgi)[ ?]' "$f" 2>/dev/null | tail -n 20000 | clean | pre "W|$f|"
  done
  if command -v fail2ban-client >/dev/null 2>&1; then
    jails=$(to 10 fail2ban-client status 2>/dev/null | sed -n 's/.*Jail list:[[:space:]]*//p' | tr ',' ' ')
    for j in $jails; do
      to 10 fail2ban-client status "$j" 2>/dev/null | awk -v j="$j" '
        /Currently banned:/ { c = $NF } /Total banned:/ { t = $NF } END { print "B|" j "|" c "|" t }'
    done
    [ -n "$jails" ] || { [ "$ME" = 0 ] || na "fail2ban status"; }
  fi
}

# ------------------------------------------------------------------ certs
# Data lines: port|<n>, name|<dns name>, path|<absolute path or glob>.
# One line per certificate (fields split by 0x1f, so parallel probes never mix):
#   T  port proto sni where verify subject issuer serial start end sha256 sans
#   F  path where -  -     -      subject issuer serial start end sha256 sans
#   U  npm-id names (an NPM proxy host and the certificate it uses)
sec_certs() {
  echo "===SECCERTS==="
  if ! command -v openssl >/dev/null 2>&1; then echo "nossl"; return; fi
  US=$(printf '\037')
  ports=""; names=""; paths=""
  while IFS='|' read -r k v; do
    case "$k" in
      port) case "$v" in '' | *[!0-9]*) ;; *) ports="$ports $v" ;; esac ;;
      name) case "$v" in *[!A-Za-z0-9.*-]* | '') ;; *) names="$names $v" ;; esac ;;
      path) case "$v" in /*) paths="$paths $v" ;; esac ;;
    esac
  done
  # fields of one PEM certificate on stdin
  certline() {
    openssl x509 -noout -nameopt RFC2253 -subject -issuer -serial -startdate -enddate -fingerprint -sha256 -text 2>/dev/null | awk -v us="$US" '
      /^subject=/ { sub(/^subject= */, ""); su = $0 }
      /^issuer=/ { sub(/^issuer= */, ""); is = $0 }
      /^serial=/ { sub(/^serial=/, ""); se = $0 }
      /^notBefore=/ { sub(/^notBefore=/, ""); nb = $0 }
      /^notAfter=/ { sub(/^notAfter=/, ""); na = $0 }
      /Fingerprint=/ { sub(/.*Fingerprint=/, ""); fp = $0 }
      sanx { gsub(/^ +/, ""); sans = substr($0, 1, 3000); sanx = 0 }
      /X509v3 Subject Alternative Name/ { sanx = 1 }
      END { if (se != "") printf "%s%s%s%s%s%s%s%s%s%s%s%s%s", su, us, is, us, se, us, nb, us, na, us, fp, us, sans }'
  }
  listen=$(ss -tln 2>/dev/null | awk 'NR > 1 { n = split($4, a, ":"); print a[n] }' | sort -un | tr '\n' ' ')
  cand=""
  for p in 443 8443 9443 465 993 995 636 7071 25 587 143 110; do
    case " $listen " in *" $p "*) cand="$cand $p" ;; esac
  done
  # Host ports containers publish for 443 / 8443 / 9443: port=container name.
  pub=""
  D=""
  if command -v docker >/dev/null 2>&1; then
    D=docker
    docker ps -q >/dev/null 2>&1 || D="sudo -n docker"
    pub=$(to 15 $D ps --format '{{.Names}} {{.Ports}}' 2>/dev/null | awk '{
      n = $1; for (i = 2; i <= NF; i++) if ($i ~ /->(443|8443|9443)\/tcp/) {
        split($i, a, "->"); m = split(a[1], b, ":"); print b[m] "=" n } }' | sort -u | tr '\n' ' ')
  fi
  for p in $ports; do cand="$cand $p"; done
  # A port a container publishes is probed once, as that container's.
  for kv in $pub; do cand=$(printf '%s\n' $cand | grep -v -x "${kv%%=*}"); done
  cand=$(printf '%s\n' $cand | sort -un | tr '\n' ' ')
  # SNI names: this host, nginx / NPM proxy hosts, per-domain certificates.
  sni=$(hostname -f 2>/dev/null)
  confs=""
  for d in /etc/nginx/sites-enabled /etc/nginx/conf.d /etc/nginx/http.d; do [ -d "$d" ] && confs="$confs $d/*"; done
  npmdata=""; npmle=""; c=""
  if [ -n "$D" ]; then
    c=$(to 15 $D ps --format '{{.Names}} {{.Image}}' 2>/dev/null | awk '$2 ~ /nginx-proxy-manager/ { print $1; exit }')
    if [ -n "$c" ]; then
      m=$(to 15 $D inspect -f '{{range .Mounts}}{{.Destination}}={{.Source}} {{end}}' "$c" 2>/dev/null)
      for kv in $m; do
        case "$kv" in /data=*) npmdata=${kv#/data=} ;; /etc/letsencrypt=*) npmle=${kv#/etc/letsencrypt=} ;; esac
      done
    fi
  fi
  [ -n "$npmdata" ] && confs="$confs $npmdata/nginx/proxy_host/*.conf"
  servernames() { # the names after every server_name in an nginx file
    awk '{ for (i = 1; i <= NF; i++) if ($i == "server_name") for (j = i + 1; j <= NF; j++) {
      t = $j; e = (t ~ /;$/); gsub(/;/, "", t); if (t != "") print t; if (e) break } }' "$1" 2>/dev/null
  }
  for f in $confs; do
    [ -f "$f" ] && [ -r "$f" ] || continue
    sni="$sni $(servernames "$f" | tr '\n' ' ')"
    case "$f" in */proxy_host/*)
      id=$(grep -o 'live/npm-[0-9]*\|custom_ssl/npm-[0-9]*' "$f" 2>/dev/null | head -n 1 | sed 's|.*/||')
      [ -n "$id" ] && echo "U${US}$id${US}$(servernames "$f" | tr '\n' ' ')" ;;
    esac
  done
  for f in /opt/*/conf/domaincerts/*.crt; do [ -f "$f" ] && { b=${f##*/}; sni="$sni ${b%.crt}"; }; done
  sni="$sni $names"
  sni=$(printf '%s\n' $sni | grep -v -e '^_$' -e '^localhost$' -e '^\*' -e '^$' | grep '\.' | sort -u | head -n 60 | tr '\n' ' ')
  probe() { # port proto sni where
    st=""
    case "$2" in smtp | imap | pop3) st="-starttls $2" ;; esac
    sn=""
    [ -n "$3" ] && sn="-servername $3"
    out=$(echo | to 5 openssl s_client -connect "127.0.0.1:$1" $sn $st 2>/dev/null)
    v=$(printf '%s\n' "$out" | sed -n 's/^ *Verify return code: \([0-9]*\).*/\1/p' | head -n 1)
    l=$(printf '%s\n' "$out" | certline)
    [ -n "$l" ] && echo "T${US}$1${US}$2${US}$3${US}$4${US}$v${US}$l"
  }
  n=0
  for p in $cand ${pub}; do
    w=""
    case "$p" in *=*) w=${p#*=}; p=${p%%=*} ;; esac
    proto=tls
    case "$p" in 25 | 587) proto=smtp ;; 143) proto=imap ;; 110) proto=pop3 ;; esac
    probe "$p" "$proto" "" "$w" &
    # The host's proxy names belong to its own ports (and to the Nginx Proxy
    # Manager container's); another container's port is probed with its
    # default certificate and the names added by hand.
    hs=$sni
    [ -n "$w" ] && [ "$w" != "$c" ] && hs=$names
    for h in $hs; do
      n=$((n + 1))
      [ $n -gt 150 ] && break
      probe "$p" "$proto" "$h" "$w" &
      [ $((n % 8)) -eq 0 ] && wait
    done
    wait
  done
  wait
  # Certificate files (#234): read only certificates, never a key.
  files="/opt/*/ssl/*/commercial/commercial.crt /opt/*/conf/domaincerts/*.crt /root/le_deploy/*/cert.pem
    /root/.acme.sh/*/*.cer $HOME/.acme.sh/*/*.cer /etc/letsencrypt/live/*/cert.pem"
  [ -n "$npmle" ] && files="$files $npmle/live/npm-*/cert.pem"
  [ -n "$npmdata" ] && files="$files $npmdata/custom_ssl/npm-*/fullchain.pem"
  for f in $files $paths; do
    case "$f" in */ca.cer | */fullchain.cer) continue ;; esac
    [ -e "$f" ] || continue
    if [ ! -r "$f" ]; then na "$f"; continue; fi
    l=$(head -c 200000 "$f" 2>/dev/null | certline)
    [ -n "$l" ] && echo "F${US}$f${US}file${US}${US}${US}${US}$l"
  done 2>/dev/null | head -n 400
  for d in /root/le_deploy /root/.acme.sh /etc/letsencrypt/live; do
    [ -d "$d" ] && [ ! -r "$d" ] && na "$d (certificates)"
  done
}

case "$MODE" in
  live) sec_live ;;
  slow)
    sec_startup
    sec_keys
    sec_hard
    sec_audit
    sec_apps
    ;;
  integrity) sec_integrity ;;
  appscan) sec_appscan ;;
  hunt) sec_hunt ;;
  logs) sec_logs ;;
  certs) sec_certs ;;
esac
echo "===SECEND==="
