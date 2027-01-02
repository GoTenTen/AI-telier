"""A picture of the app with made-up sessions and the fake CLI, without opening a window.

    cargo build --bins --examples
    python tools/probe.py out.png [place of the session in the middle]

KINDS  the sessions: claude:x, mission:title (super agent), subagent:title, under:title
       (sub agent of the last super agent), antigravity; the first one is the chief
TH     dark or light      ACC  accent colour     LAY  roulette or grid     MO  on or off
FI     usual, glass or performance                MED  free or bar           OV  on or off
SIDE   open or closed    LONG  the first conversation is long    TABLE  it has a table and links    TEXT  its size, 100 to 200
SEC    seconds before the picture (at least 10: the conversations take a moment)
ATELIER_PROBE_TAB=home, project or settings, with ATELIER_PROBE_SUBJECT=look, accounts, agents,
sounds, skills or updates; GAME=0 for a project that is not a Roblox game.
ATELIER_PROBE_TEAM=1, ATELIER_PROBE_SWITCH=0,0.5 (another team, that moment of the change), ATELIER_PROBE_FORWARD=0, ATELIER_PROBE_LIFE=working,asking,done,calm,
ATELIER_PROBE_MOCKUP=page.html opens a mock-up, with its card in the first conversation;
ATELIER_PROBE_OVER=4 opens the search over it, 4 seconds before the picture.
ATELIER_PROBE_OPEN=blender-view opens Blender's scene; BLENDER=path uses a real blender.exe.
ACCOUNTS=Perso,Travail: Claude accounts added, signed in, with their own figures.
USAGE=1 with ATELIER_PROBE_TAB=usage: some stretches of five hours already kept.
CODE=folder of a Roblox game, copied, with ATELIER_PROBE_TAB=project and ATELIER_PROBE_INSIGHT=map:
its map. ATELIER_PROBE_TURN=turn,tilt,zoom, ATELIER_PROBE_MAP_SEARCH=word, ATELIER_PROBE_MAP_CHOSEN=script.
and the others of docs/HANDOFF.md. Start two at once at least a second apart.
"""
import json, os, random, re, shutil, subprocess, sys, tempfile, time, pathlib
top = pathlib.Path(tempfile.mkdtemp(prefix='atelier-probe-'))
repo = top / 'LaMenace'; repo.mkdir(parents=True)
(repo / 'readme.txt').write_text('x')
if 'CODE' in os.environ:
    shutil.copy(pathlib.Path(os.environ['CODE'])/'default.project.json', repo); shutil.copytree(pathlib.Path(os.environ['CODE'])/'src', repo/'src')
for a in (['init','-q','-b','main'],['config','user.name','T'],['config','user.email','t@t'],['add','-A'],['commit','-q','-m','start']):
    subprocess.run(['git',*a],cwd=repo,check=True,capture_output=True)
target = pathlib.Path(os.environ.get('CARGO_TARGET_DIR') or pathlib.Path(__file__).parent.parent / 'target') / 'debug'
fake = str(target/'examples/fake_cli.exe')
out, middle = sys.argv[1], sys.argv[2] if len(sys.argv) > 2 else '0'
(top/'app').mkdir()
(top/'app/config.json').write_text(json.dumps({'projects':{'LaMenace':dict({'path':str(repo),'test':None},**({'serve':['rojo','serve']} if os.environ.get('GAME','1')=='1' else {}))},'claude':fake,'antigravity':fake,'blender':os.environ.get('BLENDER') or str(target/'examples/fake_blender.exe'),
  'settings':{'aesthetic':'on','super_account':'claude','accent':os.environ.get('ACC','bleu'),'theme':os.environ.get('TH','dark'),'project':'LaMenace','motion':os.environ.get('MO','on'),'layout':os.environ.get('LAY','roulette'),'super_limit':'3','side':os.environ.get('SIDE','open'),'finish':os.environ.get('FI','usual'),'medals':os.environ.get('MED','free'),**({'overlap':os.environ['OV']} if 'OV' in os.environ else {}),'text_size':os.environ.get('TEXT','100')}}))
if 'USAGE' in os.environ:
    def part(ai, ago, used, total, model):
        end = int(time.time()-ago*3600); said = lambda t: time.strftime('%Y-%m-%d %H:%M', time.localtime(t))
        return {'ia':ai,'date':said(end),'debut':said(end-18000),'fin':said(end),'fin_unix':end,'pourcentage_5h':used,'tokens_5h':{'total':total,'entree':int(total*.86),'sortie':int(total*.14),'cache_relu':total*11,'par_modele':{model:total} if total else {}},
                'fin_semaine':said(end+200000),'fin_semaine_unix':end//604800*604800+604800,'pourcentage_semaine':used/2,'tokens_semaine':{'total':total*3}}
    (top/'app/consommation.json').write_text(json.dumps({'tranches':[part('Claude',h,u,n,'Opus 5.6') for h,u,n in ((92,42,1510000),(86,18,640000),(68,61,2230000),(62,9,0),(44,27,980000),(38,48,1760000),(20,10,364000),(13,11,0),(6,33,1200000))]
        +[part('Antigravity Gemini',h,u,n,'gemini-3.8-flash') for h,u,n in ((60,22,1120000),(40,54,2750000),(16,35,1780000))]}))
log = top/'cli.jsonl'; pathlib.Path(str(log)+'.agy').write_text('x'); pathlib.Path(str(log)+'.usage').write_text('x'); pathlib.Path(str(log)+'.signed-in').write_text('x')
extra = [(f'claude-{i}', name, top/'app/accounts'/f'claude-{i}') for i, name in enumerate(filter(None, os.environ.get('ACCOUNTS','').split(',')))]
for i, (_, _, home) in enumerate(extra): home.mkdir(parents=True); (home/'signed-in').write_text('x'); (home/'used').write_text(str(30+i*25))
config = json.loads((top/'app/config.json').read_text()); config['accounts'] = [{'id':i,'name':n,'provider':'claude','home':str(h)} for i,n,h in extra]; (top/'app/config.json').write_text(json.dumps(config))
N=time.time(); D=86400
(top/'app/free_sessions.json').write_text(json.dumps([dict({'id':f'f{i}','name':f'Session libre {i}','account':'claude','provider':'claude','created':N,'terminal':None,'worked':6+i,'conversation':'x'},**({'finished':N} if i==4 else {})) for i in range(1,5)]))
def T(i,title,days,fin=None,**k): return dict({'id':i,'project':'LaMenace','task':title,'title':title,'branch':'atelier/'+i,'base':'HEAD','base_branch':'main','folder':str(top/'none'/i),'created':N-days*D,'account':'claude','worked':1500.0},**({'finished':N-fin*D} if fin is not None else {}),**k)
[(top/'none'/f'a{i}').mkdir(parents=True) for i in range(1,6)]
(top/'app/tasks.json').write_text(json.dumps([T('a1','Refonte complete de la map PVE',20),T('a2','Reprendre les armes du labo',13,**{'super':True}),T('a3','Lancer le hub de LaMenace',20,2,**{'super':True}),T('a4','Boutique : menu de gauche',20,0.1),T('a5','Verifier les meshes du labo',27,6,subagent=True)]))
kinds = os.environ.get('KINDS','claude,mission:Vaisseau du hub,subagent:Essai du lobby,mission:Sons du vaisseau,antigravity')
env = dict(os.environ, ATELIER_HOME=str(top), FAKE_CLI_LOG=str(log), ATELIER_PROBE_SESSIONS=kinds, ATELIER_PROBE_MIDDLE=middle, ATELIER_PROBE_AWAKE='1')
p = subprocess.Popen([str(target/'Ai-telier.exe'),'--probe',out,os.environ.get('SEC','14')],env=env)
def u(t): return json.dumps({'type':'user','message':{'role':'user','content':t}})+'\n'
def a(*b): return json.dumps({'type':'assistant','message':{'id':str(random.random()),'model':'claude-sonnet-5-5','usage':{'input_tokens':random.randint(5000,90000),'output_tokens':random.randint(500,9000),'cache_read_input_tokens':400000},'role':'assistant','content':list(b)}})+'\n'
def t(x): return {'type':'text','text':x}
def s(done, *titles): return a({'type':'tool_use','id':str(random.random()),'name':'mcp__atelier__show_steps','input':{'steps':[{'title':x,'status':'done' if i<done else 'in_progress' if i==done else 'pending'} for i,x in enumerate(titles)]}})
talks = [
 u("Ajoute un vaisseau au milieu du hub, avec un son quand on s'approche.")+s(2,'Lire le hub','Lancer les agents','Relire les sons','Fusionner')+a(t("Je découpe en **trois morceaux** et je lance l'équipe. Chacun travaille dans sa propre copie du jeu."))+a(t("Les sons sont prêts et relus. Le testeur vérifie le lobby.\n\nLe vaisseau cache le point de départ des joueurs. Je déplace le **vaisseau** ou le **point de départ** ?")),
 u("Modélise le vaisseau du hub dans Blender, puis montre-le sous quatre angles.")+s(3,'Coque','Ailes','Réacteurs','Photos','Ranger le modèle')+a(t("La coque est faite. Je passe aux ailes et aux réacteurs."))+a({'type':'tool_use','id':'r1','name':'Read','input':{'file_path':'tools/kit/vaisseau.py'}})+a(t("Les ailes semblaient trop fines vues de loin, je les épaissis.")),
 u("Vérifie que le lobby marche encore avec le vaisseau au centre.")+s(1,'Lancer les tests','Déplacer le départ','Vérifier')+a({'type':'tool_use','id':'r2','name':'Bash','input':{'command':'tools/test.sh'}})+a(t("214 tests réussis. Le point d'arrivée des joueurs tombe dans le vaisseau, je le déplace devant.")),
 u("Joue un son grave quand un joueur est à moins de 20 pas.")+s(3,'Trouver le son','Distance','Tester')+a(t("C'est fini. Le son monte doucement en approchant et s'arrête en s'éloignant.")),
]
if 'TABLE' in os.environ:
    (repo/'src').mkdir(); (repo/'src/Armes.luau').write_text('-- essai')
    talks[0] += u('Compare les armes du labo.')+a(t("J'ai comparé les **trois armes** :\n\n| Arme | Dégâts | Cadence | État |\n|---|---|---|---|\n| Pistolet | 18 | 4,0 | Prêt |\n| Fusil | 32 | 2,5 | Prêt |\n| Arc | 55 | 0,8 | À régler, voir [Armes.luau](src/Armes.luau:42) |\n\nLe réglage est dans [Armes.luau](src/Armes.luau:42), et la règle vient de la [doc Roblox](https://create.roblox.com/docs)."))
if 'ATELIER_PROBE_MOCKUP' in os.environ:
    talks[0] += u('Fais-moi une maquette de la boutique avant de coder.')+a(t("La maquette est prête. Clique sur les onglets pour l'essayer."))+a({'type':'tool_use','id':'m1','name':'mcp__atelier__show_mockup','input':{'path':os.environ['ATELIER_PROBE_MOCKUP'],'title':'Boutique'}})
if 'LONG' in os.environ: talks[0] += (u('Et la suite ?')+a(t("Le **vaisseau** est posé. Chaque aile s'allume quand un joueur approche, puis le son monte doucement jusqu'au départ.\n\nJe relis les sons avant de fusionner.")))*6
def good(log):
    for l in log.read_text(encoding='utf-8',errors='replace').splitlines():
        try: yield json.loads(l)
        except ValueError: pass
end = time.time()+8; n = 0; seen=set()
while time.time() < end:
    runs = list(good(log)) if log.exists() else []
    free = top/'app/free_sessions.json'
    ids = [x.get('conversation') for x in []] if free.exists() else []
    for k, run in enumerate(runs):
        if k in seen or 'cwd' not in run: continue
        cwd = run['cwd']; argv = run['argv']
        name = argv[argv.index('--session-id')+1] if '--session-id' in argv else 'conv'
        folder = top/'claude-home/projects'/re.sub(r'[^A-Za-z0-9]','-',cwd); folder.mkdir(parents=True,exist_ok=True)
        at = 0 if 'conductor' in cwd else (len(seen) % 3)+1
        (folder/f'{name}.jsonl').write_text(talks[at] if at < len(talks) else talks[-1], encoding='utf-8'); seen.add(k)
    time.sleep(.2)
p.wait(40)
