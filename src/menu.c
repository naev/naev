/*
 * See Licensing and Copyright notice in naev.h
 */
/**
 * @file menu.h
 *
 * @brief Handles the important game menus.
 */
/** @cond */
#include <SDL3/SDL_events.h>

#include "naev.h"
/** @endcond */

#include "menu.h"

#include "array.h"
#include "camera.h"
#include "conf.h"
#include "dev_mapedit.h"
#include "dev_uniedit.h"
#include "dialogue.h"
#include "hook.h"
#include "info.h"
#include "land.h"
#include "load.h"
#include "log.h"
#include "music.h"
#include "ndata.h"
#include "nlua_music.h"
#include "nlua_tk.h"
#include "ntracing.h"
#include "options.h"
#include "pause.h"
#include "pilot.h"
#include "player.h"
#include "plugin.h"
#include "render.h"
#include "safelanes.h"
#include "save.h"
#include "sound.h"
#include "space.h"
#include "start.h"
#include "tk/toolkit_priv.h" /* Needed for menu_main_resize */
#include "toolkit.h"

#define MAIN_WIDTH 200 /**< Main menu width. */

#define MENU_WIDTH 200  /**< Escape menu width. */
#define MENU_HEIGHT 250 /**< Escape menu height. */

#define DEATH_WIDTH 200  /**< Death menu width. */
#define DEATH_HEIGHT 200 /**< Death menu height. */

#define BUTTON_WIDTH 160 /**< Button width, standard across menus. */
#define BUTTON_HEIGHT 30 /**< Button height, standard across menus. */

#define EDITORS_EXTRA_WIDTH 60 /**< Editors menu extra width. */

#define menu_Open( f ) ( menu_open |= ( f ) ) /**< Marks a menu as opened. */
#define menu_Close( f )                                                        \
   ( menu_open &= ~( f ) ) /**< Marks a menu as closed.                        \
                            */
int menu_open      = 0;    /**< Stores the opened/closed menus. */
int bg_needs_reset = 1;    /**< Whether or not it needs a reset. */

static glTexture *main_naevLogo        = NULL; /**< Naev Logo texture. */
static int        menu_small_allowsave = 1;    /** Can save with small menu. */
extern int        save_loaded;                 /**< From save.c */

typedef struct MenuButton {
   int   id;
   char *caption;
   char *button;
   int   priority;
   // Lua stuff
   const nlua_env *env;
   int             func;
   SDL_Keycode     key;
} MenuButton;
static MenuButton *menu_buttons = NULL;

/*
 * prototypes
 */
/* Generic. */
static void menu_exit( unsigned int wid, const char *str );
/* main menu */
static int  menu_main_bkg_system( void );
static void main_menu_promptClose( unsigned int wid, const char *unused );
static void menu_main_load( unsigned int wid, const char *str );
static void menu_main_new( unsigned int wid, const char *str );
static void menu_main_credits( unsigned int wid, const char *str );
static void menu_main_cleanBG( unsigned int wid, const char *str );
/* small menu */
static void menu_small_load( unsigned int wid, const char *str );
static void menu_small_resume( unsigned int wid, const char *str );
static void menu_small_info( unsigned int wid, const char *str );
static void menu_small_exit( unsigned int wid, const char *str );
static void exit_game( void );
/* death menu */
static void menu_death_continue( unsigned int wid, const char *str );
static void menu_death_restart( unsigned int wid, const char *str );
static void menu_death_main( unsigned int wid, const char *str );
static void menu_death_close( unsigned int wid, const char *str );
/* editors menu */
static void menu_extras_open( unsigned int wid_unused, const char *unused );
static void menu_extras_close( unsigned int wid, const char *str );
/* options button. */
static void menu_options_button( unsigned int wid, const char *str );
/* plugin manager. */
static void menu_plugin_manager( unsigned int wid, const char *str );

static int sort_buttons( const void *p1, const void *p2 )
{
   const MenuButton *b1 = p1;
   const MenuButton *b2 = p2;
   if ( b1->priority < b2->priority )
      return -1;
   else if ( b1->priority > b2->priority )
      return +1;
   return strcmp( b1->caption, b2->caption );
}

static void menu_button_free( MenuButton *btn )
{
   free( btn->caption );
   free( btn->button );
   luaL_unref( naevL, LUA_REGISTRYINDEX, btn->func );
}

static void menu_small_regen( void )
{
   if ( menu_isOpen( MENU_SMALL ) ) {
      menu_small_close();
      // TODO handle info / options
      menu_small( 0, 1, 1, menu_small_allowsave );
   }
}

int menu_small_buttonRegister( const char *caption, int priority,
                               SDL_Keycode key )
{
   static int  button_idgen = 0;
   int         id;
   MenuButton *btn;

   if ( menu_buttons == NULL )
      menu_buttons = array_create( MenuButton );

   btn          = &array_grow( &menu_buttons );
   btn->id      = ++button_idgen;
   btn->caption = strdup( caption );
   SDL_asprintf( &btn->button, "btnExtra::%s::%d", caption, btn->id );
   btn->priority = priority;
   btn->env      = __NLUA_CURENV;
   btn->func     = luaL_ref( naevL, LUA_REGISTRYINDEX );
   btn->key      = key;

   id = btn->id;
   qsort( menu_buttons, array_size( menu_buttons ), sizeof( MenuButton ),
          sort_buttons );

   menu_small_regen();
   return id;
}

int menu_small_buttonUnregister( int id )
{
   for ( int i = 0; i < array_size( menu_buttons ); i++ ) {
      MenuButton *btn = &menu_buttons[i];
      if ( btn->id != id )
         continue;
      menu_button_free( btn );
      array_erase( &menu_buttons, btn, btn + 1 );

      menu_small_regen();
      return 0;
   }
   return -1;
}

void menu_small_buttonClear( void )
{
   for ( int i = 0; i < array_size( menu_buttons ); i++ ) {
      MenuButton *btn = &menu_buttons[i];
      menu_button_free( btn );
   }
   array_free( menu_buttons );
   menu_buttons = NULL;
   menu_small_regen();
}

void menu_small_buttonPurgeEnv( const nlua_env *env )
{
   for ( int i = array_size( menu_buttons ) - 1; i >= 0; i-- )
      if ( menu_buttons[i].env == env )
         menu_small_buttonUnregister( menu_buttons[i].id );
}

static void menu_small_buttonClick( unsigned int wid, const char *str )
{
   (void)wid;
   for ( int i = 0; i < array_size( menu_buttons ); i++ ) {
      MenuButton *btn = &menu_buttons[i];
      if ( strcmp( btn->button, str ) != 0 )
         continue;

      lua_rawgeti( naevL, LUA_REGISTRYINDEX, btn->func );
      if ( nlua_pcall( btn->env, 0, 0 ) ) {
         WARN( _( "Failure to run info button with id '%d':\n%s" ), btn->id,
               luaL_tolstring( naevL, -1, NULL ) );
         lua_pop( naevL, 2 );
      }
      land_needsTakeoff( 1 ); /* Script said so? */
      return;
   }
}

/**
 * Background system for the menu.
 *
 * @TODO optimize this, it's too slow
 */
static int menu_main_bkg_system( void )
{
   if ( !bg_needs_reset ) {
      pause_setSpeed( 1. );
      sound_setSpeed( 1. );
      return 0;
   }

   const nsave_t *saves;
   const char    *sys;
   double         cx, cy;

   /* Clean pilots. */
   pilots_cleanAll();
   sys = NULL;

   load_refresh();
   saves = load_getList( NULL );

   if ( array_size( saves ) > 0 ) {
      const nsave_t *ns = &saves[0];

      /* Try to apply unidiff. */
      load_gameDiff( ns[0].path );

      /* Get start position. */
      if ( spob_exists( ns[0].spob ) ) {
         const Spob *pnt = spob_get( ns[0].spob );
         if ( pnt != NULL ) {
            sys = spob_getSystemName( ns[0].spob );
            if ( sys != NULL ) {
               cx = pnt->pos.x;
               cy = pnt->pos.y;
            }
         }
      }
   }

   /* In case save game has no diff. */
   if ( !safelanes_calculated() )
      safelanes_recalculate();

   /* Fallback if necessary. */
   if ( sys == NULL ) {
      sys = start_system();
      start_position( &cx, &cy );
   }

   /* Have to normalize values by zoom. */
   cx += SCREEN_W / 4. / conf.zoom_far;
   cy += SCREEN_H / 8. / conf.zoom_far;

   /* Initialize. */
   space_init( sys, 0 ); /* More lively with simulation. */
   cam_setTargetPos( cx, cy, 0 );
   cam_setZoom( conf.zoom_far );
   pause_setSpeed( 1. );
   sound_setSpeed( 1. );

   return 0;
}

/**
 * @brief Opens the main menu (titlescreen).
 */
void menu_main( void )
{
   int          offset_logo, offset_wdw, freespace;
   unsigned int bwid, wid;
   glTexture   *tex;
   int          h, y;

   if ( menu_isOpen( MENU_MAIN ) ) {
      WARN( _( "Menu main is already open." ) );
      return;
   }

   /* Clean up land if triggered with player.gameover() while landed. */
   if ( landed )
      land_cleanup();

   /* Close all open windows. */
   toolkit_closeAll();

   /* Clean up GUI - must be done before using SCREEN_W or SCREEN_H. */
   player_cleanup();
   player_soundStop(); /* Stop sound. */
   player_resetSpeed();
   render_postprocessCleanup();
   if ( bg_needs_reset )
      space_gfxUnload( cur_system ); /* Should stop wormhole sound and such. */

   /* Play load music. */
   music_reset();
   music_choose( "load" );

   /* Load background and friends. */
   gl_freeTexture( main_naevLogo );
   tex           = gl_newImage( GFX_PATH "Naev", 0 );
   main_naevLogo = tex;
   menu_main_bkg_system();

   /* Set dimensions */
   y = 20 + ( BUTTON_HEIGHT + 20 ) * 5;
   h = y + 80;

   /* Calculate Logo and window offset. */
   freespace = SCREEN_H - tex_sh( tex ) - h;
   if ( freespace < 0 ) { /* Not enough freespace, this can get ugly. */
      offset_logo = SCREEN_W - tex_sh( tex );
      offset_wdw  = 0;
   }
   /* Otherwise space evenly. */
   else {
      offset_logo = -freespace / 4;
      offset_wdw  = freespace / 2;
   }

   /* create background image window */
   bwid = window_create( "wdwBG", "", -1, -1, -1, -1 );
   window_onClose( bwid, menu_main_cleanBG );
   window_setBorder( bwid, 0 );
   window_addImage( bwid, ( SCREEN_W - tex_sw( tex ) ) / 2., offset_logo, 0, 0,
                    "imgLogo", tex, 0 );
   window_addText( bwid, 0, 10, SCREEN_W, 30., 1, "txtBG", NULL, &cWhite,
                   naev_version( 1 ) );

   /* create menu window */
   wid = window_create( "wdwMainMenu", _( "Main Menu" ), -1, offset_wdw,
                        MAIN_WIDTH, h );
   window_setCancel( wid, main_menu_promptClose );

   /* Buttons. */
   window_addButtonKey( wid, 20, y, BUTTON_WIDTH, BUTTON_HEIGHT, "btnLoad",
                        _( "Load Game" ), menu_main_load, SDLK_L );
   y -= BUTTON_HEIGHT + 20;
   window_addButtonKey( wid, 20, y, BUTTON_WIDTH, BUTTON_HEIGHT, "btnNew",
                        _( "New Game" ), menu_main_new, SDLK_N );
   y -= BUTTON_HEIGHT + 20;
   window_addButtonKey( wid, 20, y, BUTTON_WIDTH, BUTTON_HEIGHT, "btnOptions",
                        _( "Options" ), menu_options_button, SDLK_O );
   y -= BUTTON_HEIGHT + 20;
   window_addButtonKey( wid, 20, y, BUTTON_WIDTH, BUTTON_HEIGHT, "btnPlugins",
                        _( "Plugin Manager" ), menu_plugin_manager, SDLK_P );
   y -= BUTTON_HEIGHT + 20;
   window_addButtonKey( wid, 20, y, BUTTON_WIDTH, BUTTON_HEIGHT, "btnExtras",
                        _( "Extras" ), menu_extras_open, SDLK_E );
   y -= BUTTON_HEIGHT + 20;
   window_addButtonKey( wid, 20, y, BUTTON_WIDTH, BUTTON_HEIGHT, "btnExit",
                        _( "Exit Game" ), menu_exit, SDLK_X );

   /* Disable load button if there are no saves. */
   if ( array_size( load_getList( NULL ) ) == 0 ) {
      window_disableButton( wid, "btnLoad" );
      window_setFocus( wid, "btnNew" );
   } else
      window_setFocus( wid, "btnLoad" );

   /* Make the background window a child of the menu. */
   window_setParent( bwid, wid );

   unpause_game();
   menu_Open( MENU_MAIN );
}

/**
 * @brief Resizes the main menu and its background.
 *
 * This is a one-off function that ensures the main menu's appearance
 * is consistent regardless of window resizing.
 */
void menu_main_resize( void )
{
   int w, h, bgw, bgh, tw, th;
   int offset_logo, offset_wdw, freespace;
   int menu_id, bg_id;

   if ( !menu_isOpen( MENU_MAIN ) )
      return;

   menu_id = window_get( "wdwMainMenu" );
   bg_id   = window_get( "wdwBG" );

   window_dimWindow( menu_id, &w, &h );
   window_dimWindow( bg_id, &bgw, &bgh );

   freespace = SCREEN_H - tex_sh( main_naevLogo ) - h;
   if ( freespace < 0 ) {
      offset_logo = SCREEN_H - tex_sh( main_naevLogo );
      offset_wdw  = 0;
   } else {
      offset_logo = -freespace / 4;
      offset_wdw  = freespace / 2;
   }

   window_moveWidget( bg_id, "imgLogo", ( bgw - tex_sw( main_naevLogo ) ) / 2.,
                      offset_logo );

   window_dimWidget( bg_id, "txtBG", &tw, &th );

   if ( tw > SCREEN_W ) {
      /* RIP abstractions. X must be set manually because window_moveWidget
       * transforms negative coordinates. */
      Widget *wgt = window_getwgt( bg_id, "txtBG" );
      if ( wgt )
         wgt->x = ( SCREEN_W - tw ) / 2;
   } else
      window_moveWidget( bg_id, "txtBG", ( SCREEN_W - tw ) / 2, 10. );

   window_move( menu_id, -1, offset_wdw );
}

/**
 * @brief Main menu closing prompt.
 */
static void main_menu_promptClose( unsigned int wid, const char *unused )
{
   (void)wid;
   (void)unused;
   exit_game();
}

/**
 * @brief Closes the main menu.
 */
void menu_main_close( void )
{
   if ( window_exists( "wdwMainMenu" ) ) {
      unsigned int wid = window_get( "wdwMainMenu" );
      window_destroy( wid );
   } else
      WARN( _( "Main menu does not exist." ) );

   menu_Close( MENU_MAIN );
   pause_game();
}
/**
 * @brief Function to active the load game menu.
 *    @param str Unused.
 */
static void menu_main_load( unsigned int wid, const char *str )
{
   (void)str;
   (void)wid;
   load_loadGameMenu();
}
/**
 * @brief Function to active the new game menu.
 *    @param str Unused.
 */
static void menu_main_new( unsigned int wid, const char *str )
{
   (void)str;
   (void)wid;

   /* Closes the main menu window. */
   window_destroy( wid );
   menu_Close( MENU_MAIN );
   pause_game();

   /* Start the new player. */
   player_new();
}
/**
 * @brief Function to exit the main menu and game.
 *    @param str Unused.
 */
static void menu_main_credits( unsigned int wid, const char *str )
{
   (void)wid;
   (void)str;

   const char      *filename = "credits.lua";
   static nlua_env *env      = NULL;
   static int       chunk    = LUA_NOREF;

   if ( env == NULL ) {
      env = nlua_newEnv( "credits" );
      nlua_loadStandard( env );
      nlua_loadMusic( env );
      nlua_loadTk( env );

      size_t sz;
      char  *dat = ndata_read( filename, &sz );
      if ( dat == NULL ) {
         WARN( "Failed to read '%s'.", filename );
         return;
      }

      if ( nlua_loadbuffer( naevL, dat, sz, filename ) ) {
         WARN( _( "Failed to run '%s':\n%s" ), filename,
               luaL_tolstring( naevL, -1, NULL ) );
         lua_pop( naevL, 2 );
         nlua_freeEnv( env );
         env = NULL;
         free( dat );
         return;
      }
      free( dat );
      chunk = nlua_ref( naevL, -1 );
   }

   if ( nlua_dochunkenv( env, chunk, filename ) ) {
      WARN( _( "Failed to run '%s':\n%s" ), filename,
            luaL_tolstring( naevL, -1, NULL ) );
      lua_pop( naevL, 2 );
      return;
   }

   /* We'll need to start music again. */
   music_choose( "load" );
}
/**
 * @brief Function to exit the main menu and game.
 *    @param str Unused.
 */
static void menu_exit( unsigned int wid, const char *str )
{
   (void)str;
   (void)wid;

   naev_quit();
}
/**
 * @brief Function to clean up the background window.
 *    @param wid Window to clean.
 *    @param str Unused.
 */
static void menu_main_cleanBG( unsigned int wid, const char *str )
{
   (void)wid;
   (void)str;

   gl_freeTexture( main_naevLogo );
   main_naevLogo = NULL;
}

/*
 *
 * in-game menu
 *
 */
/**
 * @brief Opens the small in-game menu.
 */
void menu_small( int docheck, int info, int options, int allowsave )
{
   int          can_save;
   unsigned int wid;
   int          y, h;

   /* Check if menu should be openable. */
   if ( docheck &&
        ( player_isFlag( PLAYER_DESTROYED ) ||
          dialogue_isOpen() || /* Shouldn't open over dialogues. */
          ( menu_isOpen( MENU_MAIN ) || menu_isOpen( MENU_DEATH ) ) ) )
      return;

   if ( menu_isOpen( MENU_SMALL ) )
      return;

   can_save             = allowsave && land_canSave();
   menu_small_allowsave = allowsave;

   h   = MENU_HEIGHT + ( BUTTON_HEIGHT + 20 ) *
                          ( array_size( menu_buttons ) - !info - !options );
   y   = 20 + ( BUTTON_HEIGHT + 20 ) *
                 ( 2 + array_size( menu_buttons ) + !!info + !!options );
   wid = window_create( "wdwMenuSmall", _( "Menu" ), -1, -1, MENU_WIDTH,
                        h + BUTTON_HEIGHT + 20 );

   window_setCancel( wid, menu_small_resume );

   // Add custom buttons at the top
   for ( int i = 0; i < array_size( menu_buttons ); i++ ) {
      const MenuButton *btn = &menu_buttons[i];
      window_addButtonKey( wid, 20, y, BUTTON_WIDTH, BUTTON_HEIGHT, btn->button,
                           btn->caption, menu_small_buttonClick, btn->key );
      y -= BUTTON_HEIGHT + 20;
   }

   window_addButtonKey( wid, 20, y, BUTTON_WIDTH, BUTTON_HEIGHT, "btnResume",
                        _( "Resume" ), menu_small_resume, SDLK_R );
   y -= BUTTON_HEIGHT + 20;
   if ( info ) {
      window_addButtonKey( wid, 20, y, BUTTON_WIDTH, BUTTON_HEIGHT, "btnInfo",
                           _( "Info" ), menu_small_info, SDLK_I );
      y -= BUTTON_HEIGHT + 20;
   }
   window_addButtonKey( wid, 20, y, BUTTON_WIDTH, BUTTON_HEIGHT, "btnSave",
                        can_save ? _( "Load / Save" ) : _( "Load" ),
                        menu_small_load, SDLK_L );
   y -= BUTTON_HEIGHT + 20;
   if ( options ) {
      window_addButtonKey( wid, 20, y, BUTTON_WIDTH, BUTTON_HEIGHT,
                           "btnOptions", _( "Options" ), menu_options_button,
                           SDLK_O );
      y -= BUTTON_HEIGHT + 20;
   }
   window_addButtonKey( wid, 20, y, BUTTON_WIDTH, BUTTON_HEIGHT, "btnExit",
                        _( "Exit to Title" ), menu_small_exit, SDLK_X );

   menu_Open( MENU_SMALL );
}

/**
 * @brief Opens the load menu.
 *    @param wid Unused.
 *    @param str Unused.
 */
static void menu_small_load( unsigned int wid, const char *str )
{
   (void)wid;
   (void)str;

   load_refresh(); /* FIXME: Substitute proper cache invalidation in case of
                      save_all() etc. */
   load_loadSnapshotMenu( player.name, !menu_small_allowsave );
}

/**
 * @brief Closes the small in-game menu.
 *    @param str Unused.
 */
static void menu_small_resume( unsigned int wid, const char *str )
{
   (void)str;
   window_destroy( wid );
   menu_Close( MENU_SMALL );
}

/**
 * @brief Closes the small menu.
 */
void menu_small_close( void )
{
   if ( window_exists( "wdwMenuSmall" ) )
      window_destroy( window_get( "wdwMenuSmall" ) );
   else
      WARN( _( "Small menu does not exist." ) );

   menu_Close( MENU_SMALL );
}

/**
 * @brief Opens the info window.
 *    @param wid Unused.
 *    @param str Unused.
 */
static void menu_small_info( unsigned int wid, const char *str )
{
   (void)str;
   (void)wid;

   menu_info( INFO_MAIN );
}

static int menu_small_exit_hook( void *unused )
{
   (void)unused;
   unsigned int wid;

   /* Still stuck in a dialogue, so we have to do another hook pass. */
   if ( dialogue_isOpen() ) {
      hook_addFunc( menu_small_exit_hook, NULL, "safe" );
      return 0;
   }

   /* Save the game. */
   if ( menu_small_allowsave && land_canSave() ) {
      if ( save_all() < 0 ) {
         // TODO, should we stop the player from exiting??
         dialogue_alert(
            _( "Failed to save game! You should exit and check the log to see "
               "what happened and then file a bug report!" ) );
      }
   }

   /* Close info menu if open. */
   if ( menu_isOpen( MENU_INFO ) ) {
      unsigned int info_wid = window_get( "wdwInfo" );
      window_destroy( info_wid );
      menu_Close( MENU_INFO );
   }

   /* Stop player sounds because sometimes they hang. */
   player_restoreControl( 0, _( "Exited game." ) );
   player_soundStop();
   NTracingMessageL( "Exited to main menu" );

   /* Clean up. */
   wid = window_get( "wdwMenuSmall" );
   window_destroy( wid );
   menu_Close( MENU_SMALL );
   menu_main();
   return 0;
}

/**
 * @brief Closes the small in-game menu and goes back to the main menu.
 *    @param str Unused.
 */
static void menu_small_exit( unsigned int wid, const char *str )
{
   (void)wid;
   (void)str;

   if ( !menu_small_allowsave && naev_canSave() && ( save_loaded != 0 ) ) {
      if ( !dialogue_YesNoRaw(
              _( "Exit to Menu?" ),
              _( "Are you sure you wish to exit to menu right now? The game "
                 "#rwill not be saved#0 since last time you landed!" ) ) )
         return;
   }

   /* Break out of potential inner loops. */
   SDL_Event event;
   SDL_memset( &event, 0, sizeof( event ) );
   event.type = SDL_LOOPDONE;
   SDL_PushEvent( &event );

   hook_addFunc( menu_small_exit_hook, NULL, "safe" );
}

/**
 * @brief Exits the game.
 */
static void exit_game( void )
{
   /* if landed we must save anyways */
   if ( naev_canSave() ) {
      save_all();
      if ( landed )
         land_cleanup();
   }
   SDL_Event quit;
   quit.type = SDL_EVENT_QUIT;
   SDL_PushEvent( &quit );
}

/**
 * @brief Reload the current saved game, when player want to continue after
 * death
 */
static void menu_death_continue( unsigned int wid, const char *str )
{
   (void)str;

   window_destroy( wid );
   menu_Close( MENU_DEATH );

   save_reload();
   player.death_counter++; /* Add death here. */
   player.ps.death_counter++;
}

/**
 * @brief Restart the game, when player want to continue after death but without
 * a saved game
 */
static void menu_death_restart( unsigned int wid, const char *str )
{
   (void)str;

   window_destroy( wid );
   menu_Close( MENU_DEATH );

   player_new();
}

/**
 * @brief Player death menu, appears when player got creamed.
 */
void menu_death( void )
{
   // TODO something better with the music
   music_reset();

   unsigned int wid = window_create( "wdwRIP", _( "Death" ), -1, -1,
                                     DEATH_WIDTH, DEATH_HEIGHT );
   window_onClose( wid, menu_death_close );

   /* Allow the player to continue if the saved game exists, if not, propose to
    * restart */
   load_refresh();
   if ( array_size( load_getList( player.name ) ) > 0 )
      window_addButtonKey( wid, 20, 20 + BUTTON_HEIGHT * 2 + 20 * 2,
                           BUTTON_WIDTH, BUTTON_HEIGHT, "btnContinue",
                           _( "Continue" ), menu_death_continue, SDLK_C );
   else
      window_addButtonKey( wid, 20, 20 + BUTTON_HEIGHT * 2 + 20 * 2,
                           BUTTON_WIDTH, BUTTON_HEIGHT, "btnRestart",
                           _( "Restart" ), menu_death_restart, SDLK_R );

   window_addButtonKey( wid, 20, 20 + ( BUTTON_HEIGHT + 20 ), BUTTON_WIDTH,
                        BUTTON_HEIGHT, "btnMain", _( "Main Menu" ),
                        menu_death_main, SDLK_M );
   window_addButtonKey( wid, 20, 20, BUTTON_WIDTH, BUTTON_HEIGHT, "btnExit",
                        _( "Exit Game" ), menu_exit, SDLK_X );
   menu_Open( MENU_DEATH );

   /* Makes it all look cooler since everything still goes on. */
   if ( !landed )
      unpause_game();
}
/**
 * @brief Closes the player death menu.
 *    @param str Unused.
 */
static void menu_death_main( unsigned int wid, const char *str )
{
   (void)str;

   window_destroy( wid );
   menu_Close( MENU_DEATH );

   /* Game will repause now since toolkit closes and reopens. */
   menu_main();
}
/**
 * @brief Hack to get around the fact the death menu unpauses the game.
 */
static void menu_death_close( unsigned int wid, const char *str )
{
   (void)wid;
   (void)str;
   pause_game(); /* Repause the game. */
}

/**
 * @brief Opens the menu options from a button.
 */
static void menu_options_button( unsigned int wid, const char *str )
{
   (void)wid;
   (void)str;
   opt_menu();
}

/**
 * @brief Menu to ask if player really wants to quit.
 */
int menu_askQuit( void )
{
   /* Asked twice, quit. */
   if ( menu_isOpen( MENU_ASKQUIT ) ) {
      exit_game();
      return 1;
   }

   /* Ask if should quit. */
   menu_Open( MENU_ASKQUIT );
   if ( dialogue_YesNoRaw( _( "Quit Naev" ),
                           _( "Are you sure you want to quit Naev?" ) ) ) {
      exit_game();
      return 1;
   }
   menu_Close( MENU_ASKQUIT );

   return 0;
}

/**
 * @brief Provisional Menu for when there will be multiple editors
 */
static void menu_extras_open( unsigned int wid, const char *unused )
{
   (void)unused;
   int h, y;

   /* Menu already open, quit. */
   if ( menu_isOpen( MENU_EDITORS ) ) {
      return;
   }

   /* Close the Main Menu */
   menu_main_close();
   unpause_game();

   /* Clear known flags - specifically for the SYSTEM_HIDDEN flag. */
   space_clearKnown();

   /* Set dimensions */
   h = 40 + ( BUTTON_HEIGHT + 20 ) * 4;
   y = -40;

   wid = window_create( "wdwExtras", _( "Extras" ), -1, -1,
                        MENU_WIDTH + EDITORS_EXTRA_WIDTH, h );
   window_setCancel( wid, menu_extras_close );

   /* Set buttons for the editors */
   window_addButtonKey( wid, 20, y, BUTTON_WIDTH + EDITORS_EXTRA_WIDTH,
                        BUTTON_HEIGHT, "btnUniverse", _( "Universe Editor" ),
                        uniedit_open, SDLK_U );
   y -= BUTTON_HEIGHT + 20;
   window_addButtonKey( wid, 20, y, BUTTON_WIDTH + EDITORS_EXTRA_WIDTH,
                        BUTTON_HEIGHT, "btnMapEdit", _( "Map Outfits" ),
                        mapedit_open, SDLK_M );
   y -= BUTTON_HEIGHT + 20;
   window_addButtonKey( wid, 20, y, BUTTON_WIDTH + EDITORS_EXTRA_WIDTH,
                        BUTTON_HEIGHT, "btnCredits", p_( "Menu|", "Credits" ),
                        menu_main_credits, SDLK_C );
   y -= BUTTON_HEIGHT + 20;
   window_addButtonKey( wid, 20, y, BUTTON_WIDTH + EDITORS_EXTRA_WIDTH,
                        BUTTON_HEIGHT, "btnMain", _( "Return to Main Menu" ),
                        menu_extras_close, SDLK_X );

   /* Editors menu is open. */
   menu_Open( MENU_EDITORS );
}

/**
 * @brief Closes the editors menu.
 *    @param str Unused.
 */
static void menu_extras_close( unsigned int wid, const char *str )
{
   (void)str;

   /* Close the Editors Menu and mark it as closed */
   window_destroy( wid );
   menu_Close( MENU_EDITORS );

   /* Restores Main Menu */
   bg_needs_reset = 0;
   menu_main();
   bg_needs_reset = 1;
}

static void menu_plugin_manager( unsigned int wid, const char *str )
{
   (void)wid;
   (void)str;
   plugin_manager();
}
